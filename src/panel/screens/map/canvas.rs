//! Draws a chart. All of New Eden, 5,485 systems and 6,991 gates, is
//! drawn again for each step of a drag, so it's made of what gpui draws
//! fastest: a gate is one stretched and turned sprite, not a path, the
//! systems are plain quads, and each kind goes in a layer of its own,
//! which spares gpui working out what covers what. Names come out as
//! there's room for them, and are shaped once.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    fill, point, prelude::*, px, App, Bounds, ContentMask, Corners, Hsla, PathBuilder, Pixels,
    Point, RenderImage, ShapedLine, SharedString, TextAlign, TextRun, TransformationMatrix, Window,
};

use super::own::{self, Face, Own};
use super::plates::{self, InTheWay, Plate, Ring, Sign};
use super::{eyes, ships, Lens};
use crate::clock::ago;
use crate::eve_data::universe::Universe;
use crate::map::bridges::Lines;
use crate::map::chart::{Camera, Chart, Crosses, Gate, Kind, Stub, MAX_GAP};
use crate::map::colors::{self, security_color, short_count, Inside, Note, Painted};
use crate::map::intel::{self, Age, Intel, Layer};
use crate::map::mining::{self, Icons};
use crate::map::popup::{contains, leader};
pub use crate::map::popup::{Area, XY};
use crate::map::rows::{Rows, Seen};
use crate::map::status::Holder;
use crate::map::watch::{Eye, Eyes};
use crate::panel::kit::{assets, paint_ring, Part as Share};
use crate::panel::screens::intel_card;
use crate::panel::theme::{color, font, size, text};
use crate::panel::tokens::{Rgb, Tokens};
use crate::pilots::pictures::{self, Look, Picture};
use crate::sovereignty::timer::Timer;

/// How far apart neighbours have to be, in pixels, for the names that
/// have room; for what their colours stand for under them; and for
/// dashes and air around systems.
const NAMES: f32 = 40.0;
const NOTES: f32 = 75.0;
pub(super) const CLOSE: f32 = 45.0;
/// And from here on who holds a system under its name, as well as its logo:
/// a name of `HOLDER` characters ends before the next system's rings.
const HOLDERS: f32 = 200.0;
const HOLDER: usize = 24;
/// Closer than this, systems can't be kept off.
const APART: f32 = 8.0;
/// On New Eden, plates this close are one.
const TOGETHER: f32 = 40.0;
/// What marks a system that a plate tells of, in radius.
const MARKED: f32 = 2.2;
/// A system's radius: this much of that distance, between these.
const RADIUS: f32 = 0.1;
const RADII: (f32, f32) = (1.5, 6.0);
/// Closer than this a system with something in its circle grows for it, so
/// much a pixel, to this radius: then there's room for it.
const GROWS: f32 = 60.0;
const GROWTH: f32 = 0.4;
const ROOMIER: f32 = 18.0;
/// From where that's a quarter of the way to the next system, in width, it
/// grows on, to this at the closest: as EVE's.
const GROWS_ON: f32 = 144.0;
pub const LARGEST: f32 = 38.0;
/// The radius from which on it's there: where there's room for three digits.
const ROOMY: f32 = 12.0;
/// A sovereignty timer's, at least: there are few, and they matter from afar.
const TIMER: f32 = 7.0;
/// What the defender lacks, of the ring of a fight.
const TRACK: f32 = 0.4;
/// How much the constellation of a fight is lit, in the fight's colour, and
/// how far its band goes past a system that grew, up to [`ROOMIER`].
const FIGHT: f32 = 0.16;
const PAST_FIGHT: f32 = 5.0;
/// The size of its number, from each radius on.
const NUMBERS: [(f32, Pixels); 5] = [
    (34.0, text::FIGURE),
    (28.0, text::TITLE),
    (22.0, text::HEADER),
    (16.0, text::DETAIL),
    (0.0, text::COUNT),
];
/// How much there is to see of a system with nothing to say.
const QUIET: f32 = 0.6;
/// A digit's height, in its size; and what's left free beside a number.
const DIGIT: f32 = 0.72;
const NUMBER_AIR: f32 = 0.8;
/// The ring around a logo.
const LOGO_RING: f32 = 2.0;
/// How big logos are asked for, the last as in the largest circle: drawn at
/// less than two thirds of its size, a picture shimmers.
pub const LOGOS: [f32; 3] = [32.0, 48.0, (LARGEST - LOGO_RING) * 2.0];
/// Gates stop this short of a system, where there's room.
pub(super) const GATE_GAP: f32 = 4.0;
const GATE_WIDTH: f32 = 1.5;
/// How much of its systems' colour a gate has: in a constellation, out of
/// it, out of the region, and from a region to another on New Eden, which
/// those cross all of.
const GATE: f32 = 0.86;
const OUT_GATE: f32 = 0.6;
const STUB_GATE: f32 = 0.45;
const FAR_GATE: f32 = 0.35;
/// A gate shorter than this, in pixels, has one colour, halfway between
/// its systems': nobody sees it blend, and it's half the sprites.
const BLENDS: f32 = 20.0;
/// The dashes of a gate out of a constellation, and out of the region.
pub(super) const DASH: (f32, f32) = (5.0, 3.0);
pub(super) const STUB_DASH: (f32, f32) = (9.0, 4.0);
pub(super) const STUB: f32 = 70.0;
/// A ring goes this far around a system, and is at least this big.
const RING: f32 = 4.0;
const SMALLEST_RING: f32 = 6.0;
/// How far the ring of the player's things is outside of the characters', and
/// of that of intel. Within the corners of what's picked.
const OWN_RING: f32 = 3.0;
const OWN_ON_INTEL: f32 = 1.5;
/// Pieces of a gate, for icons to keep off it.
const GATE_PIECE: f32 = 8.0;
/// Nothing of the map is so near to a glow: busy systems are yellow and
/// orange as well, and intel is told from them by its shape.
const INTEL_GAP: f32 = 2.0;
/// The ships around a system: how far their middles are past its glow.
/// Eight of them have room on a ring this big.
const SHIPS_AT: f32 = 8.0;
/// From a system's glow to past its ships.
const PAST_SHIPS: f32 = SHIPS_AT + ships::SIDE / 2.0 + 2.0;
/// How long the line from a system's mark to its popup is; how much of the
/// mark's half side a corner of it has, and at least; how wide its lines
/// are, and those of the system picked.
const LEADER: f32 = 14.0;
const ARM: f32 = 0.5;
const LEAST_ARM: f32 = 5.0;
const MARK: f32 = 1.0;
const PICKED_MARK: f32 = 2.0;
/// A line of text, as much taller than its letters.
const LEADING: f32 = 1.2;
/// The most lines new intel shows by itself.
const INTEL_LINES: usize = 3;
/// And how many characters of each: longer ones had room only far from
/// their system.
const INTEL_WIDTH: usize = 40;

/// A line from edge to edge of its square.
const LINE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path d="M0 3.25h8v1.5H0z"/></svg>"#;
const LINE_WIDTH: f32 = 1.5;
/// An Ansiblex's line, from afar too.
const BRIDGE_WIDTH: f32 = 2.0;
/// The way to a system, wide enough to stand apart from a gate of the same
/// colour, and how much is left of the other gates then.
const WAY_WIDTH: f32 = 3.0;
const OFF_WAY: f32 = 0.6;
/// How strong the line between two rows is, and how far from the map's edge
/// their numbers are.
const BAND: f32 = 0.14;
const NUMBER_IN: f32 = 14.0;
/// All that a number takes from there.
pub(super) const NUMBER: f32 = NUMBER_IN + 14.0;
/// How long the pieces of a bent gate are.
const BENT_PIECE: f32 = 9.0;
/// Each straight piece of it is about so long, in pixels.
const BRIDGE_PIECE: f32 = 10.0;
/// The same, there at one end and gone at the other: over a line of one
/// colour it blends it into another. Longer, as a picture's last half pixel
/// is drawn faint, and that shows the colour under it.
const FADE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 8"><linearGradient id="f"><stop offset="0" stop-opacity="0"/><stop offset="1"/></linearGradient><path d="M0 3.25h64v1.5H0z" fill="url(#f)"/></svg>"#;

/// The picture a line is made of.
#[derive(Clone, Copy)]
pub(super) enum Stroke {
    Solid,
    /// From nothing at its start to all of its colour at its end.
    Fade,
}

/// Where the names were drawn, in the window.
#[derive(Default)]
pub struct Names {
    /// New Eden is shown as its regions: there's nothing else to press.
    only_regions: bool,
    /// Those that open a region.
    regions: Vec<(u32, Area)>,
    /// And the ends of the gates to one.
    ends: Vec<(u32, XY)>,
    /// The systems', with what's said of them, the one pointed at first.
    systems: Vec<(usize, Area)>,
    /// And what's by them of my characters.
    own: Vec<(usize, Shown, Area)>,
    /// The plates, and the systems each tells of: the one its line goes to
    /// first.
    plates: Vec<(Area, Vec<usize>)>,
    /// How big the systems are that grew for what's in them.
    grown: HashMap<usize, f32>,
}

impl Names {
    /// The plates of the regions, and nothing else.
    pub(super) fn of_regions(regions: Vec<(u32, Area)>) -> Self {
        Names {
            only_regions: true,
            regions,
            ..Names::default()
        }
    }
}

/// A gate's colours, at its start and its end.
pub(super) type Inks = (Rgb, Rgb);

/// What a frame shows.
pub struct Scene {
    pub data: &'static Universe,
    pub chart: Rc<Chart>,
    pub painted: Rc<Painted>,
    /// What's said of a system by its name, a line each; all there is to
    /// say with `true`.
    pub notes: Box<dyn Fn(usize, bool) -> Vec<Note>>,
    /// They're said from afar too, of the system pointed at.
    pub notes_afar: bool,
    /// The line that says what's in the circle of the one pointed at is.
    pub says_inside: bool,
    /// Who holds a system, if it's their logo that says it.
    pub holder: Box<dyn Fn(usize) -> Option<String>>,
    /// The logos of who holds systems in sight, as far as they're there.
    pub logos: HashMap<Holder, Arc<RenderImage>>,
    pub intel: Rc<Layer>,
    /// Without who is in Local where somebody watches.
    pub news: Rc<Layer>,
    /// On the systems somebody watches.
    pub eyes: Rc<Eyes>,
    pub now: i64,
    /// The systems with a popup or the card, which say their names.
    pub linked: Vec<Linked>,
    /// What else names keep off: the list and the buttons.
    pub beside: Vec<Area>,
    /// The map's corner in the window.
    pub origin: XY,
    /// Whether the ships reported are drawn around their systems.
    pub ships_around: bool,
    /// The icons by the systems, of what my characters have there, and
    /// how many there are of each.
    pub own: Rc<HashMap<usize, Vec<(Own, usize)>>>,
    /// When the wormhole in each system was last reported.
    pub wormholes: HashMap<usize, i64>,
    /// The systems with a flag.
    pub contested: HashMap<usize, Contest>,
    /// Characters are on the plates from afar.
    pub portraits: bool,
    /// The portraits of who's in each, as `positions` has them; none if
    /// they're off.
    pub faces: HashMap<usize, Vec<Face>>,
    /// The sites by a system's name that an icon says enough of.
    pub icons: Box<dyn Fn(usize) -> Icons>,
    /// Each has its site's name after it, where there's room.
    pub site_labels: bool,
    pub sites: Rc<mining::Sites>,
    /// What's mined there, by its type.
    pub ores: HashMap<u32, Arc<RenderImage>>,
    /// The Ansiblexes, if they're wanted.
    pub bridges: Rc<Lines>,
    /// Nearby's rows, if that's what's shown; how much there is to see of
    /// their systems that come or go; and the gates on the way to systems,
    /// from their nearer end, with their colour.
    pub rows: Option<Rc<Rows>>,
    /// Their numbers: how far down each is, and between which sides.
    pub numbers: Vec<(f32, XY)>,
    pub seen: Rc<Seen>,
    pub ways: HashMap<(usize, usize), Rgb>,
    /// Each character and their system.
    pub positions: Rc<Vec<(String, usize)>>,
    /// Nodes of the chart.
    pub hovered: Option<usize>,
    pub picked: Option<usize>,
    /// The region whose name the pointer is over.
    pub hovered_region: Option<u32>,
    /// What's held down.
    pub pressed: Option<Hit>,
    pub tokens: Tokens,
    pub font: SharedString,
}

/// A system and the popup or the card that's about it.
pub struct Linked {
    pub system: usize,
    /// Where that is, from the map's corner.
    pub area: Area,
    /// How much of it is left to see.
    pub left: f32,
}

/// What marks a system that something on the map is about: the corners of
/// a square around it, and a line to its popup or card. Not a ring: those
/// are intel, my characters, and what's pointed at.
struct Mark {
    at: XY,
    /// Half its side.
    half: f32,
    width: f32,
    ink: Hsla,
    /// What's behind it, to tell it from gates.
    edge: Hsla,
    leader: Option<(XY, XY)>,
}

impl Mark {
    fn paint(&self, window: &mut Window) {
        let mut bars: Vec<Area> = Vec::new();
        let (x, y) = self.at;
        let (half, width) = (self.half, self.width);
        let arm = (half * ARM).max(LEAST_ARM);
        // From a corner along, and down, whichever corner it is.
        let mut bar = |(ax, ay): XY, (bx, by): XY| {
            bars.push(((ax.min(bx), ay.min(by)), (ax.max(bx), ay.max(by))));
        };
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let corner = (x + sx * half, y + sy * half);
            bar(corner, (corner.0 - sx * arm, corner.1 - sy * width));
            bar(corner, (corner.0 - sx * width, corner.1 - sy * arm));
        }
        if let Some((a, b)) = self.leader {
            let w = width / 2.0;
            // It's level or upright: along one of them only. The whole side
            // it's from makes it one with the corners, and no gate.
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            if dx.abs() > dy.abs() {
                let side = dx.signum();
                bar((a.0, a.1 - w), (b.0, a.1 + w));
                bar(
                    (x + side * half, y - half),
                    (x + side * (half - width), y + half),
                );
            } else {
                let side = dy.signum();
                bar((a.0 - w, a.1), (a.0 + w, b.1));
                bar(
                    (x - half, y + side * half),
                    (x + half, y + side * (half - width)),
                );
            }
        }
        for &((ax, ay), (bx, by)) in &bars {
            let out = Bounds::from_corners(pt((ax - 1.0, ay - 1.0)), pt((bx + 1.0, by + 1.0)));
            window.paint_quad(fill(out, self.edge));
        }
        for &(a, b) in &bars {
            window.paint_quad(fill(Bounds::from_corners(pt(a), pt(b)), self.ink));
        }
    }
}

/// What was made for this frame or the one before; the rest is dropped.
struct Recent<K, V> {
    now: HashMap<K, V>,
    before: HashMap<K, V>,
}

impl<K, V> Default for Recent<K, V> {
    fn default() -> Self {
        Recent {
            now: HashMap::new(),
            before: HashMap::new(),
        }
    }
}

impl<K: Eq + std::hash::Hash, V: Clone> Recent<K, V> {
    fn next_frame(&mut self) {
        self.before = std::mem::take(&mut self.now);
    }

    fn get(&mut self, key: K, make: impl FnOnce() -> V) -> V {
        let before = &mut self.before;
        let kept = |key: &K| before.remove(key).unwrap_or_else(make);
        self.now.entry(key).or_insert_with_key(kept).clone()
    }
}

/// Lines of text already shaped: names stay the same from frame to frame.
#[derive(Default)]
pub struct Shaped {
    /// Those with an age in them are new all the time.
    lines: Recent<(SharedString, u32, u32), ShapedLine>,
    /// By system: its name, its security.
    names: HashMap<usize, (ShapedLine, ShapedLine)>,
    font: SharedString,
}

impl Shaped {
    fn shape(&mut self, text: SharedString, at: Pixels, ink: Rgb, window: &Window) -> ShapedLine {
        let key = (text.clone(), f32::from(at).to_bits(), ink.0);
        let font = &self.font;
        let shape = || shape(text, font, at, ink, window);
        self.lines.get(key, shape)
    }
}

fn shape(
    text: SharedString,
    font: &SharedString,
    at: Pixels,
    ink: Rgb,
    window: &Window,
) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: gpui::font(font.clone()),
        color: color(ink),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().shape_line(text, at, &[run], None)
}

/// What goes over the ships: the names that matter, with what's said of
/// their systems, the ring around the system pointed at, and the marks of
/// those with a popup or the card.
#[derive(Default)]
pub struct OnTop {
    labels: Vec<Label>,
    /// Of the system pointed at: over those too.
    pointed: Option<Label>,
    /// Those under the labels that a plate must not dim.
    dots: Vec<Dot>,
    /// What's in them.
    filled: Vec<Filled>,
    /// Nor the rings of what's reported: where, their radius,
    /// their width and their colour.
    rings: Vec<(XY, f32, f32, Hsla)>,
    /// Around the systems with something of the player's.
    own: Vec<OwnRing>,
    ring: Option<(XY, f32, Hsla)>,
    marks: Vec<Mark>,
}

impl OnTop {
    pub fn paint(&self, t: &Tokens, window: &mut Window, cx: &mut App) {
        let background = color(t.map_background).opacity(PLATE);
        window.paint_layer(|window| {
            if let Some((at, r, ink)) = self.ring {
                ring(at, r, 1.0, ink, window);
            }
        });
        // One over the other, as each has its own edge.
        for mark in &self.marks {
            window.paint_layer(|window| mark.paint(window));
        }
        window.paint_layer(|window| {
            for label in &self.labels {
                label.paint_plate(background, window);
            }
        });
        self.paint_dots(t, window, cx);
        window.paint_layer(|window| {
            for label in &self.labels {
                label.paint_text(t, window, cx);
            }
        });
        if let Some(label) = &self.pointed {
            window.paint_layer(|window| label.paint_plate(background, window));
            self.paint_dots(t, window, cx);
            window.paint_layer(|window| label.paint_text(t, window, cx));
        }
    }

    fn paint_dots(&self, t: &Tokens, window: &mut Window, cx: &mut App) {
        window.paint_layer(|window| {
            self.dots.iter().for_each(|dot| dot.paint(window));
            self.filled.iter().for_each(|f| f.paint_ground(t, window));
            self.own.iter().for_each(|own| own.paint(t, window));
            for &(at, r, width, ink) in &self.rings {
                ring(at, r, width, ink, window);
            }
        });
        window.paint_layer(|window| {
            self.filled.iter().for_each(|f| f.paint(window, cx));
        });
    }
}

/// What's in a system's circle, `r` in radius.
#[derive(Clone)]
struct Filled {
    node: usize,
    at: XY,
    r: f32,
    what: Filling,
}

#[derive(Clone)]
enum Filling {
    Number(Box<ShapedLine>),
    Logo(Arc<RenderImage>),
}

impl Filled {
    /// What's behind a logo, which isn't all there: its holder's colour
    /// stays as a ring.
    fn paint_ground(&self, t: &Tokens, window: &mut Window) {
        if let Filling::Logo(_) = self.what {
            let r = self.r - LOGO_RING;
            disc(self.at, r, color(t.map_background), window);
        }
    }

    fn paint(&self, window: &mut Window, cx: &mut App) {
        let (x, y) = self.at;
        match &self.what {
            Filling::Number(said) => {
                let high = said.ascent + said.descent;
                let at = pt((x - f32::from(said.width) / 2.0, y - f32::from(high) / 2.0));
                let _ = said.paint(at, high, TextAlign::Left, None, window, cx);
            }
            Filling::Logo(logo) => {
                let r = self.r - LOGO_RING;
                let at = around(self.at, r);
                let _ = window.paint_image(at, at, Corners::all(px(r)), logo.clone(), 0, false);
            }
        }
    }
}

/// A system, `r` in radius.
pub(super) struct Dot {
    at: XY,
    r: f32,
    ink: Hsla,
    /// If it's a ring: what's in it, and its colour if it's too small.
    hollow: Option<(Hsla, Hsla)>,
    /// If it's a fight: the defender's share as a ring, on that ground.
    share: Option<(f32, Hsla)>,
}

/// How wide that ring is, around a circle `r` in radius.
fn share_ring(r: f32) -> f32 {
    match r {
        ..10.0 => 2.0,
        ..24.0 => 3.0,
        _ => 4.0,
    }
}

impl Dot {
    /// Have only so much of it to see.
    pub(super) fn fade(&mut self, seen: f32) {
        self.ink = self.ink.opacity(seen);
        if let Some((inside, quiet)) = &mut self.hollow {
            (*inside, *quiet) = (inside.opacity(seen), quiet.opacity(seen));
        }
        if let Some((_, ground)) = &mut self.share {
            *ground = ground.opacity(seen);
        }
    }

    pub(super) fn paint(&self, window: &mut Window) {
        let &Dot {
            at,
            r,
            ink,
            hollow,
            share,
        } = self;
        if let Some((share, ground)) = share.filter(|_| r >= 4.0) {
            disc(at, r, ground, window);
            let part = Share {
                share,
                ink,
                thin: false,
            };
            let wide = px(share_ring(r));
            paint_ring(&[part], ink.opacity(TRACK), wide, around(at, r), window);
        } else if let Some((background, quiet)) = hollow {
            self::hollow(at, r, ink, quiet, background, window);
        } else if r > 2.0 {
            disc(at, r, ink, window);
        } else {
            // Too small to tell a square from a disc, at a fifth of the
            // quads.
            window.paint_quad(fill(around(at, r), ink));
        }
    }
}

/// Text by a system: its lines, each of one or more pieces.
struct Label {
    at: XY,
    lines: Vec<Vec<ShapedLine>>,
    /// At the end of the first line.
    eye: Option<(Eye, Rgb)>,
    /// After it.
    wormhole: Option<Hole>,
    flag: Option<Flagged>,
    /// After that.
    own: Vec<Own>,
    /// Those that are wanted there, if there's room.
    wants: Vec<Own>,
    /// At the start of the line of who's there, by its index.
    faces: (usize, Vec<Face>),
    /// At the start of a line about a site, by its index: what's mined
    /// there.
    ores: HashMap<usize, Ore>,
    /// Under them all, if there's room.
    sites: Option<Sites>,
    size: XY,
    /// The system it's of, if that's on the chart.
    system: Option<usize>,
    /// The region it opens.
    region: Option<u32>,
    /// The end of a gate to there, if it's by one.
    end: Option<XY>,
    /// Over the others: new intel, and what's under the pointer.
    on_top: bool,
    /// There even without room.
    always: bool,
    /// The lines it can't do without: the rest go when there's no room.
    least: usize,
    /// The last of them that only make sense together.
    together: usize,
    /// Which of the spots by its system it's at.
    spot: usize,
    /// How much further from its system it starts.
    aside: f32,
    /// Only what stands by it, without its system's name.
    lone: bool,
    /// Under its system if it can.
    under: bool,
    /// The longer one is there instead: it only keeps its place.
    behind: bool,
}

/// A wormhole's icon, and after it when it was reported, or how many there
/// are.
struct Hole {
    ink: Rgb,
    said: Option<ShapedLine>,
}

/// The flag of a sovereignty timer, and after it its time or its score.
struct Flagged {
    runs: bool,
    ink: Rgb,
    said: Option<ShapedLine>,
}

/// What a flag by a system tells of: a fight that runs, or will.
pub struct Contest {
    pub inside: Inside,
    /// All of it, for the system pointed at.
    pub says: String,
}

/// A flag: filled while the fight runs.
pub const FLAG: [Svg; 2] = [
    ("dopamisk/map-flag", br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M3 15V1.500c3.500-2 6 1.800 10 0v7.500c-4 1.800-6.500-2-10 0" fill="none" stroke="currentColor" stroke-width="1.500" stroke-linejoin="round" stroke-linecap="round"/></svg>"#),
    ("dopamisk/map-flag-runs", br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M3 15V1.500c3.500-2 6 1.800 10 0v7.500c-4 1.800-6.500-2-10 0" fill="currentColor" stroke="currentColor" stroke-width="1.500" stroke-linejoin="round" stroke-linecap="round"/></svg>"#),
];
type Svg = (&'static str, &'static [u8]);

/// What's mined at a site, and whether it's gone. None: there's no picture.
type Ore = Option<(Arc<RenderImage>, bool)>;

/// The sites that take no words, under a system's name: on one line, or
/// each on its own with its name after it.
struct Sites {
    at: XY,
    /// Each by its place in the system's list.
    ores: Vec<(usize, Arc<RenderImage>)>,
    /// The sites' names: they have a line each then.
    names: Vec<ShapedLine>,
    /// How many characters of them at most.
    named: Option<usize>,
    /// "+2".
    more: Option<ShapedLine>,
}

const BOTH: [Side; 2] = [Side::Under, Side::Over];

/// Where sites go by a system's name.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Under,
    Over,
}

/// How a system's sites may have their names, the best first: of so many
/// characters at most, and where. Not over its name when there are `words`
/// under it: half of its sites would be at each side.
fn ways_to_name(words: bool) -> impl Iterator<Item = (usize, Side)> {
    let sides = [Side::Under, Side::Over].into_iter();
    let sides = sides.filter(move |side| *side == Side::Under || !words);
    sides.flat_map(|side| [(mining::LONGEST, side), (mining::SHORT, side)])
}

impl Sites {
    /// Where each icon is, and then what's after them, from the start.
    fn places(&self) -> impl Iterator<Item = XY> {
        let named = !self.names.is_empty();
        (0..=self.ores.len()).map(move |i| match named {
            true => (0.0, i as f32 * SITE_LINE),
            false => (i as f32 * (FACE + FACE_GAP), 0.0),
        })
    }

    fn size(&self) -> XY {
        let more = self.more.as_ref().map(|more| f32::from(more.width));
        if self.names.is_empty() {
            let icons = self.ores.len() as f32 * (FACE + FACE_GAP) - FACE_GAP;
            return (icons + more.map_or(0.0, |w| PIECE_GAP + w), SITE_LINE);
        }
        let names = self.names.iter().map(|name| f32::from(name.width));
        let wide = names.chain(more).fold(0.0, f32::max);
        let lines = self.ores.len() + usize::from(more.is_some());
        (FACE + PIECE_GAP + wide, lines as f32 * SITE_LINE)
    }

    fn area(&self) -> Area {
        let ((x, y), (w, h)) = (self.at, self.size());
        (self.at, (x + w, y + h))
    }

    fn icons(&self) -> impl Iterator<Item = (usize, Area)> + '_ {
        let ((x, y), up) = (self.at, (SITE_LINE - FACE) / 2.0);
        let ores = self.ores.iter().zip(self.places());
        ores.map(move |((i, _), (right, down))| {
            let at = (x + right, y + down + up);
            (*i, (at, (at.0 + FACE, at.1 + FACE)))
        })
    }

    fn paint(&self, window: &mut Window, cx: &mut App) {
        for ((_, ore), (_, (at, _))) in self.ores.iter().zip(self.icons()) {
            paint_ore(ore, square_at(at, FACE), false, window);
        }
        let mut say = |said: &ShapedLine, at: XY| {
            let _ = said.paint(pt(at), px(SITE_LINE), TextAlign::Left, None, window, cx);
        };
        let (x, y) = self.at;
        for (name, (_, down)) in self.names.iter().zip(self.places()) {
            say(name, (x + FACE + PIECE_GAP, y + down));
        }
        let end = self.places().last().unwrap_or_default();
        if let Some(more) = &self.more {
            // In line with the names, or after the icons.
            let right = match self.names.is_empty() {
                true => end.0 - FACE_GAP + PIECE_GAP,
                false => FACE + PIECE_GAP,
            };
            say(more, (x + right, y + end.1));
        }
    }
}

const PIECE_GAP: f32 = 5.0;
/// Between a name and another system's dot, from afar.
const DOT_AIR: f32 = 2.0;
/// The side of an eye.
pub const EYE: f32 = 14.0;
/// The side of a portrait, and what's between two of them.
pub const FACE: f32 = 18.0;
const FACE_GAP: f32 = 2.0;
/// How high a line with an ore in it is.
const SITE_LINE: f32 = FACE + 2.0;
/// How much of what's behind a name is hidden.
const PLATE: f32 = 0.85;

/// How far the glow of a system's intel goes, with its ring.
fn glow_radius(r: f32) -> f32 {
    r.max(SMALLEST_RING / 2.0) + RING + 2.0
}

/// What's taken on screen, in squares so that only what's near is
/// compared.
#[derive(Clone, Default)]
pub(super) struct Taken(HashMap<(i32, i32), Vec<Area>>);

impl Taken {
    const SQUARE: f32 = 64.0;

    fn squares((a, b): Area) -> impl Iterator<Item = (i32, i32)> {
        let at = |v: f32| (v / Self::SQUARE).floor() as i32;
        (at(a.0)..=at(b.0)).flat_map(move |x| (at(a.1)..=at(b.1)).map(move |y| (x, y)))
    }

    pub(super) fn add(&mut self, area: Area) {
        for square in Self::squares(area) {
            self.0.entry(square).or_default().push(area);
        }
    }

    pub(super) fn is_free(&self, area: Area) -> bool {
        self.is_free_but(area, None)
    }

    /// Whether nothing is there, or only what's `mine`.
    fn is_free_but(&self, area: Area, mine: Option<Area>) -> bool {
        let clear = |there: &Area| Some(*there) == mine || !Self::meet(area, *there);
        Self::squares(area).all(|s| self.0.get(&s).is_none_or(|there| there.iter().all(clear)))
    }

    /// How many are in `area`.
    pub(super) fn count(&self, area: Area) -> usize {
        let there = Self::squares(area).filter_map(|s| Some((s, self.0.get(&s)?)));
        there
            .map(|(square, there)| {
                // One in two squares counts in the first they share.
                let first = |b: &&Area| {
                    let corner = (b.0 .0.max(area.0 .0), b.0 .1.max(area.0 .1));
                    Self::meet(area, **b) && Self::squares((corner, corner)).next() == Some(square)
                };
                there.iter().filter(first).count()
            })
            .sum()
    }

    fn meet((a, b): Area, (c, d): Area) -> bool {
        a.0 < d.0 && b.0 > c.0 && a.1 < d.1 && b.1 > c.1
    }
}

impl Label {
    fn new(at: XY, lines: Vec<Vec<ShapedLine>>, on_top: bool) -> Self {
        let mut label = Label {
            at,
            size: (0.0, 0.0),
            eye: None,
            own: Vec::new(),
            wants: Vec::new(),
            wormhole: None,
            flag: None,
            faces: (0, Vec::new()),
            ores: HashMap::new(),
            sites: None,
            least: lines.len(),
            together: 0,
            spot: 0,
            lines,
            system: None,
            region: None,
            end: None,
            on_top,
            always: false,
            aside: 0.0,
            lone: false,
            under: false,
            behind: false,
        };
        label.measure();
        label
    }

    /// With an eye at the end of its first line.
    fn with_eye(mut self, eye: Option<(Eye, Rgb)>) -> Self {
        self.eye = eye;
        self.measure();
        self
    }

    /// Only its eye, the sign of a wormhole and its flag.
    fn only_marks(&mut self) {
        if self.lone {
            return;
        }
        self.faces.1.clear();
        self.lines = vec![Vec::new()];
        (self.least, self.together, self.lone) = (1, 0, true);
        self.faces.0 = 0;
        self.ores.clear();
        self.own.clear();
        self.wants.clear();
        if let Some(hole) = &mut self.wormhole {
            hole.said = None;
        }
        if let Some(flag) = &mut self.flag {
            flag.said = None;
        }
        self.measure();
    }

    /// Has its icons too, if nothing is where they'd be: a name has never
    /// less room for them.
    fn add_own(&mut self, taken: &mut Taken, dots: &Taken) {
        if self.lone || self.wants.is_empty() {
            return;
        }
        let ((x, y), (w, h)) = (self.at, self.size);
        self.own = std::mem::take(&mut self.wants);
        self.measure();
        let more = self.size.0 - w;
        if more <= 0.0 {
            return;
        }
        // Its end by the system stays where it is.
        let on_left = self.is_on_left();
        let from = if on_left { x - more } else { x + w + 0.1 };
        let strip = ((from, y), (from + more - 0.1, y + h));
        if taken.is_free(strip) && dots.is_free(strip) {
            taken.add(strip);
            if on_left {
                self.at.0 -= more;
            }
        } else {
            self.own.clear();
            self.measure();
        }
    }

    /// Has its sites under it too, or over it, if nothing is where they'd
    /// be: they never cost a name its place, nor are some left out. In place
    /// of those it has; false if there's no room.
    fn add_sites(
        &mut self,
        mut sites: Sites,
        sides: &[Side],
        taken: &mut Taken,
        dots: &Taken,
    ) -> bool {
        if self.lone || sites.ores.is_empty() {
            return false;
        }
        let ((x, y), (w, h)) = (self.at, self.size);
        // Its end by the system is the name's.
        let x = match self.is_on_left() {
            true => (x + w - sites.size().0).min(x),
            false => x,
        };
        let mine = self.sites.as_ref().map(Sites::area);
        let (wide, high) = sites.size();
        let free = |&at: &XY| {
            let area = (at, (at.0 + wide, at.1 + high));
            taken.is_free_but(area, mine) && dots.is_free(area)
        };
        let at = sides.iter().map(|side| match side {
            Side::Under => (x, y + h),
            Side::Over => (x, y - high),
        });
        let at = at.into_iter().find(free);
        if let Some(at) = at {
            sites.at = at;
            taken.add(sites.area());
            self.sites = Some(sites);
        }
        at.is_some()
    }

    /// Has a line more under it, and under its sites' place, if nothing is
    /// there: it stays where it is, and costs nobody their place.
    fn add_line(&mut self, line: ShapedLine, taken: &mut Taken) -> bool {
        // Under one that's over its system is the system.
        if self.lone || self.spot == OVER {
            return false;
        }
        let ((x, y), (w, h)) = (self.at, self.size);
        let wide = w.max(f32::from(line.width));
        let left = if self.is_on_left() { x + w - wide } else { x };
        let (end, down) = (left + wide, line_height());
        // What it gets wider by, and the line.
        let beside = match self.is_on_left() {
            true => ((left, y), (x, y + h)),
            false => ((x + w, y), (end, y + h)),
        };
        let under = ((left, y + h), (end, y + h + down));
        let sites = self.sites.as_ref().map(Sites::area);
        let moved = sites.filter(|(at, _)| at.1 >= y + h);
        let moved = moved.map(|(a, b)| ((a.0, a.1 + down), (b.0, b.1 + down)));
        let mut areas = [Some(under), moved, (wide > w).then_some(beside)]
            .into_iter()
            .flatten();
        if !areas.all(|area| taken.is_free_but(area, sites)) {
            return false;
        }
        if let (Some(sites), Some((at, _))) = (&mut self.sites, moved) {
            sites.at = at;
        }
        self.lines.push(vec![line]);
        (self.at.0, self.size) = (left, (wide, h + down));
        self.areas().for_each(|area| taken.add(area));
        true
    }

    /// How far right of the others a line starts: those left of their
    /// system end by it, but not a column of ores.
    fn indent(&self, parts: &[(Part<'_>, f32, f32)]) -> f32 {
        if !self.is_on_left() || !self.ores.is_empty() {
            return 0.0;
        }
        self.size.0 - parts.last().map_or(0.0, |(_, x, wide)| x + wide)
    }

    fn is_on_left(&self) -> bool {
        [2, 3, 7].contains(&self.spot)
    }

    /// Put marks without a name close under a system, or over or beside it,
    /// so that nobody takes it for a neighbour's: `r` is how far the system
    /// goes with its rings. It's there even without room.
    fn place_eye(&mut self, (x, y): XY, r: f32, taken: &mut Taken, dots: &Taken) {
        let ((w, h), r) = (self.size, r + 1.0);
        let spots = [
            (x - w / 2.0, y + r),
            (x - w / 2.0, y - r - h),
            (x + r, y - h / 2.0),
            (x - r - w, y - h / 2.0),
        ];
        let is_free = |&&(x, y): &&XY| {
            let area = ((x, y), (x + w, y + h));
            taken.is_free(area) && dots.is_free(area)
        };
        self.at = *spots.iter().find(is_free).unwrap_or(&spots[0]);
        taken.add(self.area());
    }

    fn measure(&mut self) {
        let wide = |line| {
            let parts = self.parts(line);
            parts.last().map_or(0.0, |(_, x, w)| x + w)
        };
        let wide = (0..self.lines.len()).map(wide).fold(0.0, f32::max);
        self.size = (wide, self.down_to(self.lines.len()));
    }

    /// How high a line is.
    fn high(&self, line: usize) -> f32 {
        match self.ores.contains_key(&line) {
            true => SITE_LINE,
            false => line_height(),
        }
    }

    /// How far down a line starts.
    fn down_to(&self, line: usize) -> f32 {
        (0..line).map(|line| self.high(line)).sum()
    }

    /// What a line has, each with how far right of its start it is, and how
    /// wide.
    fn parts(&self, line: usize) -> Vec<(Part<'_>, f32, f32)> {
        let faces = self.faces.1.iter().filter(|_| self.faces.0 == line);
        let faces = faces.map(|face| (Part::Face(face), FACE));
        let ore = self.ores.get(&line).map(|ore| (Part::Ore(ore), FACE));
        let pieces = self.lines[line].iter();
        let pieces = pieces.map(|p| (Part::Text(p), f32::from(p.width)));
        let eye = self
            .eye
            .iter()
            .map(|(eye, ink)| (Part::Eye(*eye, *ink), EYE));
        let own = self.own.iter().map(|own| (Part::Own(*own), EYE));
        let hole = self.wormhole.iter().flat_map(|hole| {
            let said = hole.said.iter();
            let said = said.map(|said| (Part::Text(said), f32::from(said.width)));
            std::iter::once((Part::Wormhole(hole.ink), EYE)).chain(said)
        });
        let flag = self.flag.iter().flat_map(|flag| {
            let said = flag.said.iter();
            let said = said.map(|said| (Part::Text(said), f32::from(said.width)));
            std::iter::once((Part::Flag(flag.runs, flag.ink), EYE)).chain(said)
        });
        let marks = eye.chain(flag).chain(hole).chain(own).filter(|_| line == 0);
        let mut x = 0.0;
        let mut parts: Vec<(Part, f32, f32)> = Vec::new();
        for (part, wide) in faces.chain(ore).chain(pieces).chain(marks) {
            if let Some((before, ..)) = parts.last() {
                x += match (before, &part) {
                    (Part::Face(_), Part::Face(_)) => FACE_GAP,
                    _ => PIECE_GAP,
                };
            }
            parts.push((part, x, wide));
            x += wide;
        }
        parts
    }

    /// Where its portraits and icons are.
    fn own_areas(&self) -> Vec<(Shown, Area)> {
        let sites = self.sites.iter().flat_map(Sites::icons);
        let mut areas: Vec<(Shown, Area)> = sites.map(|(i, a)| (Shown::Site(i), a)).collect();
        for line in 0..self.lines.len() {
            let y = self.at.1 + self.down_to(line);
            let parts = self.parts(line);
            let indent = self.indent(&parts);
            for (part, x, wide) in parts {
                let shown = match part {
                    Part::Face(_) => Shown::Faces,
                    Part::Own(own) => Shown::Own(own),
                    Part::Wormhole(_) => Shown::Wormhole,
                    _ => continue,
                };
                let left = self.at.0 + indent + x;
                let end = (left + wide, y + self.high(line));
                match areas.last_mut() {
                    Some((Shown::Faces, area)) if shown == Shown::Faces => area.1 = end,
                    _ => areas.push((shown, ((left, y), end))),
                }
            }
        }
        areas
    }

    fn area(&self) -> Area {
        (self.at, (self.at.0 + self.size.0, self.at.1 + self.size.1))
    }

    /// The same, and that of its sites.
    fn areas(&self) -> impl Iterator<Item = Area> {
        let sites = self.sites.as_ref().map(Sites::area);
        std::iter::once(self.area()).chain(sites)
    }

    /// The spots by a system of radius `r`: right of it, left, under, over,
    /// and level with it.
    fn spots(&self, (x, y): XY, r: f32) -> [XY; 8] {
        let aside = r + RING + 3.0 + self.aside;
        let (w, h) = self.size;
        [
            (x + aside, y + 2.0),
            (x + aside, y - h - 2.0),
            (x - aside - w, y + 2.0),
            (x - aside - w, y - h - 2.0),
            (x - w / 2.0, y + aside),
            (x - w / 2.0, y - aside - h),
            (x + aside, y - h / 2.0),
            (x - aside - w, y - h / 2.0),
        ]
    }

    /// Put it by a system of radius `r` where nothing is yet, over as few
    /// `dots` as it can, shorter if it has to be; false if there's
    /// no room. One that's always there goes over others then, but not under
    /// what's in `beside` if it can.
    fn place(
        &mut self,
        (x, y): XY,
        r: f32,
        taken: &mut Taken,
        dots: &Taken,
        beside: &Taken,
    ) -> bool {
        let spots = self.spots((x, y), r);
        // How many dots it would be over, and where.
        let mut best: Option<(usize, usize)> = None;
        let order = match self.under {
            true => UNDER_FIRST,
            false => std::array::from_fn(|spot| spot),
        };
        for spot in order {
            self.at = spots[spot];
            if !taken.is_free(self.area()) {
                continue;
            }
            let over = dots.count(self.area());
            if best.is_none_or(|(least, _)| over < least) {
                best = Some((over, spot));
            }
            if over == 0 {
                break;
            }
        }
        if let Some((_, spot)) = best {
            (self.at, self.spot) = (spots[spot], spot);
            taken.add(self.area());
            return true;
        }
        if self.lines.len() > self.least {
            let less = self.lines.len() - self.together.max(1);
            self.lines.truncate(less.max(self.least));
            self.together = 0;
            self.measure();
            return self.place((x, y), r, taken, dots, beside);
        }
        let seen = |&spot: &usize| {
            let ((x, y), (w, h)) = (spots[spot], self.size);
            beside.is_free(((x, y), (x + w, y + h)))
        };
        self.spot = order.into_iter().find(seen).unwrap_or(order[0]);
        self.at = spots[self.spot];
        if self.always {
            taken.add(self.area());
        }
        self.always
    }

    /// Put it by a system of radius `r`, whatever it covers but `beside`: at
    /// the same spot as `short`, so that it doesn't jump, if all of it is
    /// in the map there. If nowhere is off the first of `beside`, it's the
    /// next that counts.
    fn put(&mut self, at: XY, r: f32, short: Option<usize>, map: Area, beside: &[&Taken]) {
        let spots = self.spots(at, r);
        let ((left, top), (right, bottom)) = map;
        let (w, h) = self.size;
        let fits = |(x, y): XY, beside: &Taken| {
            let inside = x >= left && y >= top && x + w <= right && y + h <= bottom;
            inside && beside.is_free(((x, y), (x + w, y + h)))
        };
        let first = short.unwrap_or(0);
        let spot = beside.iter().find_map(|beside| {
            let mut order = [first].into_iter().chain(0..spots.len());
            order.find(|&spot| fits(spots[spot], beside))
        });
        self.spot = spot.unwrap_or(first);
        self.at = spot.map_or_else(
            || {
                let (x, y) = spots[first];
                (x.min(right - w).max(left), y.min(bottom - h).max(top))
            },
            |spot| spots[spot],
        );
    }

    /// What's behind it is dimmed, not hidden: gates go on under names.
    fn paint_plate(&self, background: Hsla, window: &mut Window) {
        let pad = if self.lone { 0.0 } else { PIECE_GAP / 2.0 };
        for ((left, top), (right, bottom)) in self.areas() {
            let plate = Bounds::from_corners(pt((left - pad, top)), pt((right + pad, bottom)));
            window.paint_quad(fill(plate, background));
        }
    }

    fn paint_text(&self, t: &Tokens, window: &mut Window, cx: &mut App) {
        if let Some(sites) = &self.sites {
            sites.paint(window, cx);
        }
        for line in 0..self.lines.len() {
            let (y, high) = (self.at.1 + self.down_to(line), self.high(line));
            let parts = self.parts(line);
            let indent = self.indent(&parts);
            for (part, x, wide) in parts {
                let x = self.at.0 + indent + x;
                let up = (high - wide) / 2.0;
                let square = |side: f32| square_at((x, y + up), side);
                match part {
                    Part::Text(piece) => {
                        let (at, high) = (pt((x, y)), px(high));
                        let _ = piece.paint(at, high, TextAlign::Left, None, window, cx);
                    }
                    Part::Eye(eye, ink) => icon(eyes::eye(eye), square(EYE), ink, window, cx),
                    Part::Own(own) => icon(own.picture(), square(EYE), t.text, window, cx),
                    Part::Wormhole(ink) => {
                        let picture = (assets::WORMHOLE, assets::WORMHOLE_SVG);
                        icon(picture, square(EYE), ink, window, cx)
                    }
                    Part::Flag(runs, ink) => {
                        let picture = FLAG[usize::from(runs)];
                        icon(picture, square(EYE), ink, window, cx)
                    }
                    Part::Face(Some(face)) => {
                        let (at, round) = (square(FACE), Corners::all(px(FACE / 2.0)));
                        let _ = window.paint_image(at, at, round, face.clone(), 0, false);
                    }
                    Part::Ore(Some((ore, gone))) => paint_ore(ore, square(FACE), *gone, window),
                    // The others' names are level with its own.
                    Part::Ore(None) => {}
                    // A pilot in general.
                    Part::Face(None) => {
                        icon(own::PILOT, square(FACE), t.text_secondary, window, cx)
                    }
                }
            }
        }
    }
}

/// A part of a line.
enum Part<'a> {
    Face(&'a Face),
    Ore(&'a Ore),
    Text(&'a ShapedLine),
    Eye(Eye, Rgb),
    Own(Own),
    Wormhole(Rgb),
    Flag(bool, Rgb),
}

/// What's by a system's name to point at: what's there of my characters, or
/// a site, by its place in the system's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shown {
    Faces,
    Own(Own),
    Wormhole,
    /// A plate, by the system its line goes to.
    Plate,
    Site(usize),
}

impl Shown {
    /// Tells them apart by one system.
    pub fn index(self) -> usize {
        match self {
            Shown::Faces => 0,
            Shown::Own(own) => 1 + own as usize,
            Shown::Plate => 1 + Own::ALL.len(),
            Shown::Wormhole => 2 + Own::ALL.len(),
            Shown::Site(i) => 3 + Own::ALL.len() + i,
        }
    }
}

/// Grey if it's gone.
fn paint_ore(ore: &Arc<RenderImage>, at: Bounds<Pixels>, gone: bool, window: &mut Window) {
    let _ = window.paint_image(at, at, Corners::default(), ore.clone(), 0, gone);
}

pub(super) fn square_at((x, y): XY, side: f32) -> Bounds<Pixels> {
    Bounds::new(pt((x.round(), y.round())), gpui::size(px(side), px(side)))
}

pub(super) fn icon(
    (path, svg): (&'static str, &'static [u8]),
    at: Bounds<Pixels>,
    ink: Rgb,
    window: &mut Window,
    cx: &App,
) {
    let unit = TransformationMatrix::unit();
    let _ = window.paint_svg(at, path.into(), Some(svg), unit, color(ink), cx);
}

/// The spot right over a system.
const OVER: usize = 5;
/// The order of a label's spots for one that's under its system.
const UNDER_FIRST: [usize; 8] = [4, 0, 2, 1, 3, 5, 6, 7];

fn line_height() -> f32 {
    f32::from(text::DETAIL) * LEADING
}

pub(super) fn pt((x, y): XY) -> Point<Pixels> {
    point(px(x), px(y))
}

/// What a dot takes, `r` in radius.
fn square((x, y): XY, r: f32) -> Area {
    ((x - r, y - r), (x + r, y + r))
}

fn around((x, y): XY, r: f32) -> Bounds<Pixels> {
    Bounds::from_corners(pt((x - r, y - r)), pt((x + r, y + r)))
}

fn disc(at: XY, r: f32, ink: Hsla, window: &mut Window) {
    window.paint_quad(fill(around(at, r), ink).corner_radii(px(r)));
}

/// Like a disc, but what's behind it is all there is in it. From so far
/// that a ring has no room it's as quiet as a system with nothing to say:
/// a dimmer `ink` would say something else.
fn hollow(at: XY, r: f32, ink: Hsla, quiet: Hsla, background: Hsla, window: &mut Window) {
    if r < 2.0 {
        disc(at, r, quiet, window);
        return;
    }
    disc(at, r, background, window);
    ring(
        at,
        r,
        if r > 3.0 { size::MAP_RING.into() } else { 1.0 },
        ink,
        window,
    );
}

/// Where systems are that something is seen of in `bounds`: names reach right
/// of one, and a little below. Close up there's more around them, and more
/// said.
pub fn reach(bounds: Bounds<Pixels>, gap: f32) -> Bounds<Pixels> {
    let (before, after) = match gap >= NOTES {
        true => ((310.0, 150.0), LARGEST + PAST_SHIPS + RING + 4.0),
        false => ((180.0, 60.0), 20.0),
    };
    Bounds::from_corners(
        bounds.origin - pt(before),
        bounds.bottom_right() + pt((after, after)),
    )
}

/// Black or white, whichever is read better on `fill`.
pub fn number_ink(fill: Rgb) -> Rgb {
    let inks = colors::INKS.map(Rgb);
    let [black, white] = inks.map(|ink| ink.contrast(fill));
    inks[usize::from(white > black)]
}

/// What's grey as there's nothing to say, or nothing there.
pub fn quiet_fill(t: &Tokens) -> Rgb {
    t.map_background.mix(t.map_system, QUIET)
}

/// For a 0 on that: as quiet as still can be read.
pub fn quiet_ink(t: &Tokens) -> Rgb {
    let fill = quiet_fill(t);
    let ink = number_ink(fill);
    let dimmer = (0..10).map(|step| fill.mix(ink, step as f32 / 10.0));
    let mut read = dimmer.filter(|ink| ink.contrast(fill) >= 4.5);
    read.next().unwrap_or(ink)
}

fn ring(at: XY, r: f32, width: f32, ink: Hsla, window: &mut Window) {
    let ring = fill(around(at, r), gpui::transparent_black())
        .corner_radii(px(r))
        .border_widths(px(width))
        .border_color(ink);
    window.paint_quad(ring);
}

/// How far the ring of the player's things goes around a system of radius
/// `r`: around that of what's `reported`, or of who's `there`.
fn own_ring(r: f32, reported: bool, there: bool) -> f32 {
    let mine = (r + RING).max(SMALLEST_RING);
    match (reported, there) {
        (true, _) => glow_radius(r) + OWN_ON_INTEL,
        (_, true) => mine + OWN_RING,
        _ => mine,
    }
}

/// How much further out than others the name of a system of radius `r` starts,
/// with the ring of the player's things going as far as `own`. Without: the
/// larger it is, the further its rings go beside the name.
fn room_for_rings(r: f32, own: Option<f32>) -> f32 {
    own.map_or(1.5 + (r - RADII.1).max(0.0) * 0.1, |own| own - r)
}

/// The ring of a system with something of the player's.
struct OwnRing {
    at: XY,
    r: f32,
    /// How far the characters' ring goes, if any are there.
    who: Option<f32>,
}

impl OwnRing {
    /// Edged with the background, to be told from gates and another ring.
    fn paint(&self, t: &Tokens, window: &mut Window) {
        let (at, r, wide) = (self.at, self.r, f32::from(size::MAP_RING));
        ring(at, r + 1.0, wide + 2.0, color(t.map_background), window);
        ring(at, r, wide, color(t.text_strong), window);
        if let Some(r) = self.who {
            ring(at, r, 2.0, color(t.primary), window);
        }
    }
}

/// A straight line as one sprite: the picture of a line, stretched along
/// and turned.
pub(super) fn line(stroke: Stroke, a: XY, b: XY, ink: Rgb, window: &mut Window, cx: &App) {
    line_of(GATE_WIDTH, stroke, a, b, ink, window, cx);
}

fn line_of(
    width: f32,
    stroke: Stroke,
    (ax, ay): XY,
    (bx, by): XY,
    ink: Rgb,
    window: &mut Window,
    cx: &App,
) {
    let (dx, dy) = (bx - ax, by - ay);
    let len = dx.hypot(dy);
    if len < 0.5 {
        return;
    }
    let scale = window.scale_factor();
    let (name, svg, size) = match stroke {
        Stroke::Solid => ("dopamisk/map-line", LINE_SVG, (8.0, 8.0)),
        Stroke::Fade => ("dopamisk/map-fade", FADE_SVG, (64.0, 8.0)),
    };
    // In device pixels: the sprite is at the origin, and turns about its
    // middle.
    let (long, high) = ((size.0 * scale).round(), (size.1 * scale).round());
    let (ux, uy) = (dx / len, dy / len);
    let along = len * scale / long;
    let across = width / LINE_WIDTH;
    let turn = [[ux * along, -uy * across], [uy * along, ux * across]];
    let middle = ((ax + dx / 2.0) * scale, (ay + dy / 2.0) * scale);
    let transformation = TransformationMatrix {
        rotation_scale: turn,
        translation: [
            middle.0 - (turn[0][0] * long + turn[0][1] * high) / 2.0,
            middle.1 - (turn[1][0] * long + turn[1][1] * high) / 2.0,
        ],
    };
    let bounds = Bounds::new(Point::default(), gpui::size(px(size.0), px(size.1)));
    let _ = window.paint_svg(
        bounds,
        name.into(),
        Some(svg),
        transformation,
        color(ink),
        cx,
    );
}

pub(super) fn length(a: XY, b: XY) -> f32 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// Each dash has the colour of where it is.
pub(super) fn dashed(
    a: XY,
    b: XY,
    (on, off): (f32, f32),
    inks: Inks,
    window: &mut Window,
    cx: &App,
) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = length(a, b);
    let at = |d: f32| (a.0 + dx * d / len, a.1 + dy * d / len);
    let mut from = 0.0;
    while from < len {
        let to = (from + on).min(len);
        let ink = inks.0.mix(inks.1, (from + to) / 2.0 / len);
        line(Stroke::Solid, at(from), at(to), ink, window, cx);
        from += on + off;
    }
}

/// A gate that goes `bend` pixels over what's between its ends, `dashes` or
/// not.
fn bent(a: XY, b: XY, bend: f32, dashes: bool, inks: Inks, window: &mut Window, cx: &App) {
    let (middle, over) = ((a.0 + b.0) / 2.0, a.1.min(b.1) - bend * 2.0);
    let at = |i: f32| {
        let (p, q, r) = ((1.0 - i) * (1.0 - i), 2.0 * i * (1.0 - i), i * i);
        let y = p * a.1 + q * over + r * b.1;
        (p * a.0 + q * middle + r * b.0, y)
    };
    let pieces = (length(a, b) / BENT_PIECE).ceil().clamp(4.0, 128.0);
    let part = if dashes {
        DASH.0 / (DASH.0 + DASH.1)
    } else {
        1.0
    };
    for i in 0..pieces as usize {
        let i = i as f32;
        let ink = inks.0.mix(inks.1, (i + 0.5) / pieces);
        let (from, to) = (at(i / pieces), at((i + part) / pieces));
        line(Stroke::Solid, from, to, ink, window, cx);
    }
}

/// How a gate `len` pixels long is drawn: a line of one colour, and what
/// goes over it to blend it into another, if there's anything to see.
pub(super) fn blend((a, b): Inks, len: f32) -> (Rgb, Option<Rgb>) {
    match (a == b, len < BLENDS) {
        (true, _) => (a, None),
        (_, true) => (a.mix(b, 0.5), None),
        _ => (a, Some(b)),
    }
}

/// The segment with `gap` cut off each end; whole if little would be left.
pub(super) fn shorten(a: XY, b: XY, gap: f32) -> (XY, XY) {
    shorten_ends(a, b, (gap, gap))
}

/// The same, with as much cut off `a` and `b` as `gaps` says.
pub(super) fn shorten_ends(a: XY, b: XY, gaps: (f32, f32)) -> (XY, XY) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len <= 2.0 * (gaps.0 + gaps.1) {
        return (a, b);
    }
    let (x, y) = (dx / len, dy / len);
    (
        (a.0 + x * gaps.0, a.1 + y * gaps.0),
        (b.0 - x * gaps.1, b.1 - y * gaps.1),
    )
}

/// Whether the segment comes near the box, for leaving out what isn't
/// seen: by its bounds, which is close enough.
pub(super) fn touches(a: XY, b: XY, w: &Bounds<Pixels>) -> bool {
    let (left, top) = (f32::from(w.origin.x), f32::from(w.origin.y));
    let (right, bottom) = (f32::from(w.right()), f32::from(w.bottom()));
    a.0.max(b.0) >= left && a.0.min(b.0) <= right && a.1.max(b.1) >= top && a.1.min(b.1) <= bottom
}

/// A system's radius at this zoom, with nothing in its circle nor reported.
pub fn radius(gap: f32) -> f32 {
    (gap * RADIUS).clamp(RADII.0, RADII.1)
}

/// The same with either.
fn radius_filled(gap: f32) -> f32 {
    let more = (gap - GROWS).max(0.0) * GROWTH;
    let on = ((gap - GROWS_ON) / (MAX_GAP - GROWS_ON)).clamp(0.0, 1.0);
    (radius(gap) + more).min(ROOMIER) + on * (LARGEST - ROOMIER)
}

/// Which of [`LOGOS`] is for the circles at this zoom.
pub fn logo(gap: f32) -> usize {
    let side = (radius_filled(gap) - LOGO_RING) * 2.0;
    let last = LOGOS.len() - 1;
    LOGOS.iter().position(|&s| s >= side).unwrap_or(last)
}

/// How far a number goes from the middle of a circle: at the height of its
/// corners.
fn room_in(r: f32, size: Pixels) -> f32 {
    let half = f32::from(size) * DIGIT / 2.0;
    (r * r - half * half).max(0.0).sqrt() - NUMBER_AIR
}

/// What's in the circle of a timer, `r` in radius and of the colour `fill`:
/// its time on that, or its score in a ring.
fn timer_said(
    inside: Inside,
    r: f32,
    fill: Rgb,
    t: &Tokens,
    mut shape: impl FnMut(&str, Pixels, Rgb) -> ShapedLine,
) -> Option<ShapedLine> {
    let (ink, size) = match inside {
        Inside::Runs(_) => (t.text_strong, number_size(r - 1.0)),
        _ => (number_ink(fill), number_size(r)),
    };
    let ring = match inside {
        Inside::Runs(_) => share_ring(r),
        _ => 0.0,
    };
    let room = room_in(r - ring, size);
    let mut shaped = None;
    for said in inside.timer_words() {
        let line = shaped.insert(shape(&said, size, ink));
        if f32::from(line.width) / 2.0 <= room {
            break;
        }
    }
    shaped
}

/// The picture of a holder's logo, `side` pixels wide, and that.
pub fn logo_of(holder: Holder, side: u32) -> (Picture, u32) {
    let (look, id) = match holder {
        Holder::Alliance(id) => (Look::Alliance, id),
        // Factions have theirs among the corporations'.
        Holder::Faction(id) => (Look::Corporation, id),
    };
    let picture = match look {
        _ if side > pictures::SIDE => Picture::Large(look, id),
        Look::Alliance => Picture::Alliance(id),
        _ => Picture::Corporation(id),
    };
    (picture, side)
}

/// The circle of a timer as it is on the map, `r` in radius, for a list.
pub fn timer_circle(timer: &Timer, now: i64, r: f32, t: Tokens) -> impl IntoElement {
    let inside = Inside::of_timer(timer, now);
    let fill = Rgb(colors::timer_color(timer, now));
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
        let middle = bounds.center();
        let at = (f32::from(middle.x), f32::from(middle.y));
        let dot = timer_dot(Some(inside), at, r, fill, color(t.surface_popup));
        window.paint_layer(|window| dot.paint(window));
        let font = font(cx);
        let said = timer_said(inside, r, fill, &t, |said, size, ink| {
            shape(said.to_string().into(), &font, size, ink, window)
        });
        if let Some(said) = said {
            let what = Filling::Number(Box::new(said));
            let node = 0;
            let filled = Filled { node, at, r, what };
            window.paint_layer(|window| filled.paint(window, cx));
        }
    };
    gpui::canvas(|_, _, _| {}, paint)
        .flex_none()
        .size(px(r * 2.0))
}

/// A disc until the fight starts, then the defender's share as a ring: an
/// empty one while EVE doesn't say.
fn timer_dot(inside: Option<Inside>, at: XY, r: f32, ink: Rgb, ground: Hsla) -> Dot {
    let (share, hollow) = match inside {
        Some(Inside::Runs(Some(score))) => (Some((score as f32 / 100.0, ground)), None),
        Some(Inside::Runs(None)) => (None, Some((ground, color(ink)))),
        _ => (None, None),
    };
    Dot {
        at,
        r,
        ink: color(ink),
        hollow,
        share,
    }
}

fn number_size(r: f32) -> Pixels {
    let size = NUMBERS.iter().find(|(from, _)| r >= *from);
    size.map_or(text::COUNT, |(_, size)| *size)
}

/// The radius of a system. One with intel is as big as if it had something in
/// its circle, or it would be lost among those.
pub fn radius_of(painted: &Painted, intel: &Layer, system: usize, gap: f32) -> f32 {
    match painted.inside(system) {
        Some(inside) if inside.is_timer() => radius_filled(gap).max(TIMER),
        None if !intel.contains_key(&system) => radius(gap),
        _ => radius_filled(gap),
    }
}

/// The most that is at this zoom, whatever the map is about: what's beside a
/// system goes by it, and stays where it is when that changes.
pub fn widest(gap: f32) -> f32 {
    radius_filled(gap).max(TIMER)
}

/// Whether circles are big enough at this zoom for what's in them.
pub fn shows_inside(gap: f32) -> bool {
    radius_filled(gap) >= ROOMY
}

/// From the middle of a system, `r` in radius, to its mark: past the glow,
/// and the ships with `ships`.
pub fn clearance(r: f32, gap: f32, ships: bool) -> f32 {
    let ships = ships && gap >= CLOSE;
    let past = if ships { PAST_SHIPS } else { 0.0 };
    r.max(SMALLEST_RING / 2.0) + RING + 4.0 + past
}

/// From the middle of a system to its popup or card: there's a line from
/// its mark to that.
pub fn aside(r: f32, gap: f32, ships: bool) -> f32 {
    clearance(r, gap, ships) + LEADER
}

/// From the middle of a system to the middles of the ships around it.
pub fn to_ships(r: f32) -> f32 {
    r.max(SMALLEST_RING / 2.0) + RING + 2.0 + SHIPS_AT
}

/// Whether ships are drawn around systems at this zoom.
pub fn has_ships(gap: f32) -> bool {
    gap >= CLOSE
}

/// Whether what's in systems close together is on one plate.
pub fn shares_plates(kind: Kind, gap: f32) -> bool {
    kind == Kind::NewEden || gap < 2.0 * APART
}

/// Whether the constellations of fights are lit at this zoom. Nearby's
/// `rows` have no constellations.
pub fn lights_fights(gap: f32, rows: bool) -> bool {
    gap >= APART && !rows
}

/// What they're lit with.
pub fn fight_fill(t: &Tokens) -> Rgb {
    t.map_background.mix(Rgb(colors::CONTESTED), FIGHT)
}

/// Whether names are shown at this zoom, and popups open by themselves.
pub fn is_close(gap: f32) -> bool {
    gap >= NAMES
}

/// Where a stub ends, on screen: as far from a large system, `r` in radius,
/// as from others.
fn stub_end((x, y): XY, dir: XY, r: f32) -> XY {
    let long = STUB + (r - ROOMIER).max(0.0);
    (x + dir.0 * long, y + dir.1 * long)
}

/// What's at a pixel of the map's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// A node of the chart.
    Node(usize),
    /// A region, by its name on New Eden or the end of a gate to it.
    Region(u32),
}

/// How near a system the pointer has to be.
pub const REACH: f32 = 12.0;
/// How far around a system's dot it's still on it, whatever name is there.
const ON_DOT: f32 = 4.0;

impl Lens {
    pub fn hit(&self, at: Point<Pixels>, chart: &Chart) -> Option<Hit> {
        let at = (f32::from(at.x), f32::from(at.y));
        // A plate is as good as its system, if it's of one alone.
        if let Some((_, systems)) = self.plate_at(at) {
            return match systems[..] {
                [system] => chart.node(system).map(Hit::Node),
                _ => None,
            };
        }
        let over = |(_, area): &&(u32, Area)| contains(*area, at);
        let name = self.names.regions.iter().find(over);
        let name = name.map(|(region, _)| Hit::Region(*region));
        if self.names.only_regions {
            return name;
        }
        let camera = self.camera(chart);
        let (w, h) = self.size;
        let on_map = (at.0 - self.origin.0, at.1 - self.origin.1);
        let size = |n: usize| self.names.grown.get(&chart.nodes[n].system).copied();
        let reach = match self.names.grown.is_empty() {
            true => REACH,
            false => LARGEST + ON_DOT,
        };
        let node = chart.nearest(camera.to_chart(on_map, w, h), reach / camera.scale);
        let small = radius(camera.gap(chart));
        let r = node.and_then(size).unwrap_or(small);
        let node = node.and_then(|n| {
            let place = camera.to_screen(chart.nodes[n].at, w, h);
            let far = length(place, on_map);
            (far <= REACH.max(r + ON_DOT)).then_some((Hit::Node(n), far))
        });
        let far = |&(region, end): &(u32, XY)| (Hit::Region(region), length(end, at));
        let dot = (self.names.ends.iter().map(far))
            .chain(node)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        // The names on New Eden are over many systems, and all there is to
        // press from afar.
        if chart.kind == Kind::NewEden && name.is_some() {
            return name;
        }
        dot_or_name(dot, name, r)
    }

    /// What's there of my characters: of which system, and where.
    pub fn own(&self, at: Point<Pixels>) -> Option<(usize, Shown, Area)> {
        let at = (f32::from(at.x), f32::from(at.y));
        // As in `hit`, a plate comes first.
        if let Some((area, systems)) = self.plate_at(at) {
            return Some((*systems.first()?, Shown::Plate, *area));
        }
        let mut own = self.names.own.iter();
        own.find(|(_, _, area)| contains(*area, at)).copied()
    }

    /// A plate of several systems is there: a press can't tell which.
    pub fn is_shared(&self, at: Point<Pixels>) -> bool {
        let plate = self.plate_at((f32::from(at.x), f32::from(at.y)));
        plate.is_some_and(|(_, systems)| systems.len() > 1)
    }

    fn plate_at(&self, at: XY) -> Option<&(Area, Vec<usize>)> {
        let mut plates = self.names.plates.iter();
        plates.find(|(area, _)| contains(*area, at))
    }

    /// The systems that the plate with a line to `system` tells of.
    pub fn on_plate(&self, system: usize) -> &[usize] {
        let mut plates = self.names.plates.iter().map(|(_, systems)| &systems[..]);
        let plate = plates.find(|systems| systems.first() == Some(&system));
        plate.unwrap_or_default()
    }

    /// The system whose name is there.
    pub fn named(&self, at: Point<Pixels>) -> Option<usize> {
        let at = (f32::from(at.x), f32::from(at.y));
        let mut names = self.names.systems.iter();
        let name = names.find(|(_, area)| contains(*area, at));
        name.map(|(system, _)| *system)
    }
}

/// What a press picks: the nearest `dot`, so far away and `r` in radius, if
/// it's on it; then the `name` it's on; then the dot if it's near.
fn dot_or_name(dot: Option<(Hit, f32)>, name: Option<Hit>, r: f32) -> Option<Hit> {
    let within = |far: f32| dot.filter(|(_, d)| *d <= far).map(|(hit, _)| hit);
    within(r + ON_DOT).or(name).or(within(REACH))
}

impl Scene {
    /// All but what goes on top, which it leaves in `on_top`.
    pub fn paint(
        &self,
        lens: &RefCell<Lens>,
        shaped: &RefCell<Shaped>,
        on_top: &RefCell<OnTop>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let origin = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        let camera = self.measure(lens, bounds);
        let mut shaped = shaped.borrow_mut();
        if shaped.font != self.font {
            *shaped = Shaped {
                font: self.font.clone(),
                ..Default::default()
            };
        }
        shaped.lines.next_frame();
        let mask = ContentMask { bounds };
        let (names, over) = window.with_content_mask(Some(mask), |window| {
            window.paint_quad(fill(bounds, color(self.tokens.map_background)));
            self.paint_chart(camera, origin, bounds, &mut shaped, window, cx)
        });
        let mut lens = lens.borrow_mut();
        lens.names = names;
        *on_top.borrow_mut() = over;
    }

    /// Keep where the map is drawn, and say where it looks.
    pub(super) fn measure(&self, lens: &RefCell<Lens>, bounds: Bounds<Pixels>) -> Camera {
        let mut lens = lens.borrow_mut();
        lens.origin = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        lens.size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        lens.go(&self.chart, self.rows.as_deref());
        lens.camera(&self.chart)
    }

    fn system_color(&self, system: usize) -> Hsla {
        match self.painted.systems.get(system).copied().flatten() {
            Some(c) => color(Rgb(c)),
            // Its 0 is read on that, whatever is around it.
            None if self.painted.inside(system).is_some() => color(quiet_fill(&self.tokens)),
            // Nothing to say: there, but quiet.
            None => self.quiet(),
        }
    }

    /// The radius of a system.
    pub(super) fn radius_of(&self, system: usize, gap: f32) -> f32 {
        radius_of(&self.painted, &self.intel, system, gap)
    }

    /// That of a node, and what goes in its circle.
    fn filled(
        &self,
        node: usize,
        at: XY,
        gap: f32,
        shaped: &mut Shaped,
        window: &Window,
    ) -> Option<Filled> {
        let system = self.chart.nodes[node].system;
        // It comes once the system is there, as its name does.
        let there = || self.seen_of(system) >= 1.0;
        let inside = self.painted.inside(system).filter(|_| there())?;
        let r = self.radius_of(system, gap);
        let what = match inside {
            Inside::Count(n) => {
                Filling::Number(Box::new(self.number(system, n, r, shaped, window)))
            }
            // Until it's there the circle is as it is from afar.
            Inside::Holder(holder) => Filling::Logo(self.logos.get(&holder)?.clone()),
            Inside::Starts(_) | Inside::Runs(_) => {
                let fill = self.painted.systems[system].map(Rgb)?;
                let shape = |said: &str, size, ink| {
                    shaped.shape(said.to_string().into(), size, ink, window)
                };
                Filling::Number(Box::new(timer_said(inside, r, fill, &self.tokens, shape)?))
            }
        };
        Some(Filled { node, at, r, what })
    }

    /// As long as there's room for it, in the ink that's read best there.
    fn number(
        &self,
        system: usize,
        n: u32,
        r: f32,
        shaped: &mut Shaped,
        window: &Window,
    ) -> ShapedLine {
        let size = number_size(r);
        let ink = match self.painted.systems[system].map(Rgb) {
            Some(fill) if self.painted.hollow.systems.contains(&system) => fill,
            Some(fill) => number_ink(fill),
            None => quiet_ink(&self.tokens),
        };
        let room = room_in(r, size);
        let shaped = RefCell::new(shaped);
        let shape =
            |said: &str| (shaped.borrow_mut()).shape(said.to_string().into(), size, ink, window);
        let said = short_count(n, |said| f32::from(shape(said).width) / 2.0 <= room);
        shape(&said)
    }

    fn quiet(&self) -> Hsla {
        color(self.tokens.map_system).opacity(QUIET)
    }

    /// The dot of a system, `r` in radius.
    pub(super) fn dot(&self, system: usize, at: XY, r: f32) -> Dot {
        let inside = self.painted.inside(system).filter(|i| i.is_timer());
        if let Some((inside, &Some(ink))) = inside.zip(self.painted.systems.get(system)) {
            let ground = color(self.tokens.map_background);
            return timer_dot(Some(inside), at, r, Rgb(ink), ground);
        }
        let hollow = self.painted.hollow.systems.contains(&system);
        Dot {
            at,
            r,
            ink: self.system_color(system),
            hollow: hollow.then(|| (color(self.tokens.map_background), self.quiet())),
            share: None,
        }
    }

    /// Whether the colour of a system must not be dimmed by a name over it:
    /// a dimmer one says something else.
    fn speaks(&self, system: usize) -> bool {
        (self.notes_afar && self.painted.systems[system].is_some()) || self.has_timer(system)
    }

    /// Whether a sign by its name says something by itself.
    fn has_sign(&self, system: usize) -> bool {
        self.wormholes.contains_key(&system) || self.contested.contains_key(&system)
    }

    /// Whether the map is about its sovereignty timer.
    fn has_timer(&self, system: usize) -> bool {
        self.painted.inside(system).is_some_and(Inside::is_timer)
    }

    /// Light the constellations where a fight runs, as its command nodes are
    /// somewhere in them: a band under their systems and the gates between.
    /// All there is of it is here. Not from so far that it's a blot, nor
    /// under Nearby's rows, which have no constellations.
    fn paint_fights(&self, places: &[XY], gap: f32, near: &Bounds<Pixels>, window: &mut Window) {
        if self.painted.fights.is_empty() || !lights_fights(gap, self.rows.is_some()) {
            return;
        }
        let t = &self.tokens;
        // Opaque: where two pieces meet it's no stronger.
        let ink = color(fight_fill(t));
        let half = radius_filled(gap).min(ROOMIER) + PAST_FIGHT;
        let lit = |node: usize| {
            let system = self.chart.nodes[node].system;
            let constellation = self.data.systems[system].constellation;
            self.painted.fights.contains(&constellation)
        };
        window.paint_layer(|window| {
            let nodes = (0..places.len()).filter(|&n| lit(n));
            for n in nodes.filter(|&n| near.contains(&pt(places[n]))) {
                disc(places[n], half, ink, window);
            }
            let gates = self.chart.gates.iter();
            let gates = gates.filter(|g| g.crosses == Crosses::Nothing && lit(g.a));
            for (a, b) in gates.map(|g| (places[g.a], places[g.b])) {
                let mut band = PathBuilder::stroke(px(half * 2.0));
                band.move_to(pt(a));
                band.line_to(pt(b));
                let band = band.build().ok().filter(|_| touches(a, b, near));
                if let Some(band) = band {
                    window.paint_path(band, ink);
                }
            }
        });
    }

    /// How much there is to see of a system.
    fn seen_of(&self, system: usize) -> f32 {
        self.seen.get(&system).copied().unwrap_or(1.0)
    }

    /// Whether a system is on the way to one, or it's one there's a way to.
    fn is_on_way(&self, system: usize) -> bool {
        (self.ways.keys()).any(|&(from, to)| from == system || to == system)
    }

    /// The lines between Nearby's rows: `place` says where a place is.
    fn paint_bands(&self, place: impl Fn(XY) -> XY, map: Bounds<Pixels>, window: &mut Window) {
        let Some(rows) = self.rows.as_ref() else {
            return;
        };
        let t = &self.tokens;
        let ink = color(t.map_background.mix(t.text_strong, BAND));
        for middle in rows.middles() {
            let y = px(place((0.0, middle + rows.high / 2.0)).1.round());
            let line =
                Bounds::from_corners(point(map.left(), y), point(map.right(), y + size::LINE));
            window.paint_quad(fill(line, ink));
        }
    }

    /// The number of each of Nearby's rows at both its ends, over what's there.
    fn paint_numbers(
        &self,
        (left, top): XY,
        shaped: &mut Shaped,
        window: &mut Window,
        cx: &mut App,
    ) {
        let t = &self.tokens;
        let ground = color(t.map_background).opacity(PLATE);
        let high = f32::from(text::HEADER) * LEADING;
        for (n, &(middle, (from, to))) in self.numbers.iter().enumerate() {
            let number = n.to_string().into();
            let number = shaped.shape(number, text::HEADER, t.text_secondary, window);
            let wide = f32::from(number.width);
            for x in [from + NUMBER_IN, to - NUMBER_IN - wide] {
                let at = pt((left + x, top + middle - high / 2.0));
                let under = Bounds::new(at, gpui::size(number.width, px(high)));
                window.paint_quad(fill(under, ground));
                let _ = number.paint(at, px(high), TextAlign::Left, None, window, cx);
            }
        }
    }

    /// How far a gate along one of Nearby's rows bends over it, on screen.
    fn bend(&self, gate: &Gate, scale: f32) -> f32 {
        let (a, b) = (self.chart.nodes[gate.a], self.chart.nodes[gate.b]);
        let bend = |rows: &Rc<Rows>| rows.bend((a.system, b.system), (a.at, b.at));
        self.rows.as_ref().map_or(0.0, bend) * scale
    }

    /// How much of its systems' colours a gate has.
    pub(super) fn gate_strength(&self, gate: &Gate, on: Kind) -> f32 {
        match gate.crosses {
            Crosses::Region if on == Kind::NewEden => FAR_GATE,
            Crosses::Nothing => GATE,
            _ => OUT_GATE,
        }
    }

    /// The colours of a gate between two systems, `strength` of them: the
    /// rest is the background, so that gates that cross don't add up.
    pub(super) fn gate_inks(&self, a: usize, b: usize, strength: f32) -> Inks {
        let t = &self.tokens;
        let end = |system: usize| {
            let said = self.painted.systems.get(system).copied().flatten();
            // Nothing to say there: as grey as it is.
            let ink = said.map_or(t.map_gate, Rgb);
            t.map_background.mix(ink, strength)
        };
        (end(a), end(b))
    }

    /// Where the names that open a region went, and the ends of the gates
    /// they're by, and what goes on top.
    fn paint_chart(
        &self,
        camera: Camera,
        origin: XY,
        bounds: Bounds<Pixels>,
        shaped: &mut Shaped,
        window: &mut Window,
        cx: &mut App,
    ) -> (Names, OnTop) {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let chart = &*self.chart;
        let t = &self.tokens;
        let gap = camera.gap(chart);
        // Of a system with nothing in its circle nor reported; the others are
        // bigger.
        let r = radius(gap);
        let size = |node: usize| self.radius_of(chart.nodes[node].system, gap);
        let place = |at: XY| {
            let (x, y) = camera.to_screen(at, w, h);
            (origin.0 + x, origin.1 + y)
        };
        let places: Vec<XY> = chart.nodes.iter().map(|n| place(n.at)).collect();
        let near = reach(bounds, gap);
        let seen: Vec<usize> = (0..places.len())
            .filter(|&n| near.contains(&pt(places[n])))
            .collect();
        let stub = |s: &Stub| {
            let from = places[s.inside];
            (from, stub_end(from, s.dir, size(s.inside)), s.outside)
        };
        let ends: Vec<(XY, XY, usize)> = chart.stubs.iter().map(stub).collect();
        let in_sight = |(a, b, _): &&(XY, XY, usize)| touches(*a, *b, &near);
        // Of an Ansiblex with one end here, a piece with the other's name.
        let bridge_ends: Vec<(XY, XY, usize)> = self.bridges.stubs.iter().map(stub).collect();
        let stubs = ends.iter().chain(&bridge_ends).filter(in_sight);
        let stubs: Vec<(XY, XY, usize)> = stubs.copied().collect();

        // What blends gates into the colour of their other end, over them.
        let mut blends: Vec<(XY, XY, Rgb)> = Vec::new();
        let mut ways: Vec<(XY, XY, Rgb)> = Vec::new();
        self.paint_bands(place, bounds, window);
        self.paint_fights(&places, gap, &near, window);
        window.paint_layer(|window| {
            // Where names are, gates leave the systems some air.
            let air = |node: usize| match gap >= CLOSE {
                true => size(node) + GATE_GAP,
                false => 0.0,
            };
            for g in &chart.gates {
                let (a, b) = (places[g.a], places[g.b]);
                let bend = self.bend(g, camera.scale);
                let over = |at: XY| (at.0, at.1 - bend);
                if !touches(a, b, &bounds) && !touches(over(a), over(b), &bounds) {
                    continue;
                }
                let (a, b) = shorten_ends(a, b, (air(g.a), air(g.b)));
                let far = g.crosses == Crosses::Region && chart.kind == Kind::NewEden;
                let out = g.crosses != Crosses::Nothing;
                let system = |node: usize| chart.nodes[node].system;
                let (from, to) = (system(g.a), system(g.b));
                let way = self.ways.get(&(from, to));
                if let Some(ink) = way.or_else(|| self.ways.get(&(to, from))) {
                    ways.push((a, b, *ink));
                    continue;
                }
                let strength = self.gate_strength(g, chart.kind)
                    * if self.ways.is_empty() { 1.0 } else { OFF_WAY }
                    * self.seen_of(from).min(self.seen_of(to));
                let inks = self.gate_inks(from, to, strength);
                if bend > 0.0 {
                    bent(a, b, bend, out, inks, window, cx);
                    continue;
                }
                // Dashes are many sprites: only where they can be told.
                if out && !far && gap >= CLOSE {
                    dashed(a, b, DASH, inks, window, cx);
                    continue;
                }
                let (ink, into) = blend(inks, length(a, b));
                line(Stroke::Solid, a, b, ink, window, cx);
                blends.extend(into.map(|ink| (a, b, ink)));
            }
            for (stub, &(a, b, outside)) in chart.stubs.iter().zip(&ends) {
                if !touches(a, b, &near) {
                    continue;
                }
                let (a, b) = shorten_ends(a, b, (size(stub.inside) + GATE_GAP, r + GATE_GAP));
                let inks = self.gate_inks(chart.nodes[stub.inside].system, outside, STUB_GATE);
                dashed(a, b, STUB_DASH, inks, window, cx);
            }
        });
        window.paint_layer(|window| {
            for &(a, b, ink) in &blends {
                line(Stroke::Fade, a, b, ink, window, cx);
            }
        });
        window.paint_layer(|window| {
            for &(a, b, ink) in &ways {
                line_of(WAY_WIDTH, Stroke::Solid, a, b, ink, window, cx);
            }
        });
        // Over the gates, under the systems and the names.
        window.paint_layer(|window| {
            let air = |node: usize| match gap >= CLOSE {
                true => size(node) + GATE_GAP,
                false => 0.0,
            };
            let ink = t.map_bridge;
            let mut paint = |a: XY, b: XY| {
                if touches(a, b, &near) {
                    line_of(BRIDGE_WIDTH, Stroke::Solid, a, b, ink, window, cx);
                }
            };
            for (way, &(a, b)) in self.bridges.lines.iter().zip(&self.bridges.ends) {
                let long = length(place(way.a), place(way.b)).max(1.0);
                // As gates, off the systems if there's room.
                let cut = |air: f32| if long > 4.0 * air { air / long } else { 0.0 };
                let (cut, end) = (cut(air(a)), cut(air(b)));
                let pieces = (long / BRIDGE_PIECE).ceil().clamp(1.0, 64.0);
                let at = |i: f32| place(way.at(cut + (1.0 - cut - end) * i / pieces));
                for i in 0..pieces as usize {
                    paint(at(i as f32), at(i as f32 + 1.0));
                }
            }
            for (stub, &(a, b, _)) in self.bridges.stubs.iter().zip(&bridge_ends) {
                let air = (size(stub.inside) + GATE_GAP, r + GATE_GAP);
                let (a, b) = shorten_ends(a, b, air);
                paint(a, b);
            }
        });

        let regions: Vec<(u32, XY)> = (chart.regions.iter())
            .map(|&(region, middle)| (region, place(middle)))
            .filter(|(_, middle)| near.contains(&pt(*middle)))
            .collect();
        let map = (origin, (origin.0 + w, origin.1 + h));
        // Where the lines are, for icons to keep off them.
        let mut lines = Taken::default();
        if gap >= APART && !self.own.is_empty() {
            let ways = chart.gates.iter().map(|g| (places[g.a], places[g.b]));
            let ways = ways.chain(stubs.iter().map(|s| (s.0, s.1)));
            let bridges = self.bridges.lines.iter().flat_map(|way| {
                let at = move |i: u8| place(way.at(f32::from(i) / 8.0));
                (0..8).map(move |i| (at(i), at(i + 1)))
            });
            for (a, b) in ways.chain(bridges).filter(|(a, b)| touches(*a, *b, &near)) {
                let pieces = (length(a, b) / GATE_PIECE).ceil().max(1.0);
                for i in 0..=pieces as usize {
                    let part = i as f32 / pieces;
                    let at = (a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part);
                    if near.contains(&pt(at)) {
                        lines.add(square(at, 1.5));
                    }
                }
            }
        }
        let (labels, pointed, plates) = self.labels(
            &places, &seen, &stubs, &regions, &lines, gap, map, shaped, window,
        );
        let own = self.own_rings(&places, &seen, &plates, gap);
        let background = color(t.map_background);
        let opens = |l: &Label| Some((l.region?, l.area()));
        let opens = labels.iter().filter_map(opens).collect();
        // Without its name nothing says where a gate goes, or answers there.
        let end = |l: &Label| Some((l.region?, l.end?));
        let ends = labels.iter().filter_map(end).collect();
        let of = |l: &Label| {
            let system = l.system?;
            Some(l.areas().map(move |area| (system, area)))
        };
        let grown = seen.iter().filter(|&&n| size(n) > r);
        let names = Names {
            only_regions: false,
            grown: grown.map(|&n| (chart.nodes[n].system, size(n))).collect(),
            regions: opens,
            ends,
            systems: (pointed.iter().chain(&labels))
                .filter_map(of)
                .flatten()
                .collect(),
            own: (pointed.iter().chain(&labels))
                .filter_map(|l| Some((l.system?, l.own_areas())))
                .flat_map(|(system, own)| own.into_iter().map(move |(s, a)| (system, s, a)))
                .collect(),
            plates: (plates.iter())
                .map(|plate| {
                    let systems = plate.group.nodes.iter().map(|&n| chart.nodes[n].system);
                    (plate.area, systems.collect())
                })
                .collect(),
        };
        let (over, under): (Vec<Label>, Vec<Label>) = labels.into_iter().partition(|l| l.on_top);
        let new_eden = chart.kind == Kind::NewEden;
        let plate = |label: &Label| match (self.pressed, label.region == self.hovered_region) {
            _ if label.region.is_none() => background.opacity(PLATE),
            (Some(Hit::Region(region)), _) if Some(region) == label.region => color(t.pressed),
            (_, true) => color(t.hover),
            // From afar there are systems under them, not gates.
            _ if new_eden => background.opacity(0.7),
            _ => background.opacity(PLATE),
        };
        // Names of regions on New Eden are over their systems, so is what
        // dims those.
        let over_systems = |l: &&Label| new_eden && l.region.is_some();
        window.paint_layer(|window| {
            for label in under.iter().filter(|l| !over_systems(l)) {
                label.paint_plate(plate(label), window);
            }
        });
        window.paint_layer(|window| {
            for plate in &plates {
                if let Some((from, to)) = plate.line() {
                    line(Stroke::Solid, from, to, t.text_secondary, window, cx);
                }
            }
        });
        // Systems are close together from afar: the rings go over all of
        // them, the last reported on top.
        let intel = |&n: &usize| {
            let around = glow_radius(size(n));
            Some((self.intel.get(&chart.nodes[n].system)?, places[n], around))
        };
        let mut intel: Vec<(&Intel, XY, f32)> = seen.iter().filter_map(intel).collect();
        // A ring means to look out.
        intel.retain(|(intel, ..)| !intel.only_friends);
        intel.sort_by_key(|(intel, ..)| (!intel.clear, intel.time));
        window.paint_layer(|window| {
            for (_, at, around) in &intel {
                disc(*at, around + INTEL_GAP, background, window);
            }
            for (intel, at, around) in &intel {
                let ink = self.intel_color(intel).opacity(0.35);
                disc(*at, *around, ink, window);
            }
            for &n in &seen {
                let system = chart.nodes[n].system;
                let mut dot = self.dot(system, places[n], size(n));
                dot.fade(self.seen_of(system));
                dot.paint(window);
            }
            for &(_, end, system) in &stubs {
                self.dot(system, end, r * 0.7).paint(window);
            }
            self.paint_rings(&places, &stubs, gap, window);
        });
        window.paint_layer(|window| {
            for label in under.iter().filter(over_systems) {
                label.paint_plate(plate(label), window);
            }
            for &n in &seen {
                let system = chart.nodes[n].system;
                if self.speaks(system) {
                    self.dot(system, places[n], size(n)).paint(window);
                }
            }
        });
        let filled: Vec<Filled> = (seen.iter())
            .filter(|_| shows_inside(gap))
            .filter_map(|&n| self.filled(n, places[n], gap, shaped, window))
            .collect();
        window.paint_layer(|window| {
            filled.iter().for_each(|f| f.paint_ground(t, window));
        });
        window.paint_layer(|window| {
            filled.iter().for_each(|f| f.paint(window, cx));
        });
        window.paint_layer(|window| {
            // The others that share the icons: rings would be one over the
            // other.
            for plate in plates.iter().filter(|_| gap < NAMES) {
                for &n in &plate.group.nodes[1..] {
                    disc(places[n], MARKED, color(t.text_strong), window);
                }
            }
            own.iter().for_each(|own| own.paint(t, window));
        });
        // After all that has a ground: nothing covers a ring.
        let ring_of = |&(intel, at, around): &(&Intel, XY, f32)| {
            let width = if intel.is_fresh(self.now) { 2.0 } else { 1.0 };
            (at, around, width, self.intel_color(intel))
        };
        let rings: Vec<(XY, f32, f32, Hsla)> = intel.iter().map(ring_of).collect();
        window.paint_layer(|window| {
            for &(at, r, width, ink) in &rings {
                ring(at, r, width, ink, window);
            }
        });
        window.paint_layer(|window| {
            for label in &under {
                label.paint_text(t, window, cx);
            }
        });
        window.paint_layer(|window| {
            for plate in &plates {
                plate.paint_outline(t, window, cx);
            }
        });
        window.paint_layer(|window| {
            for plate in &plates {
                plate.paint_signs(t, window, cx);
            }
        });
        window.paint_layer(|window| {
            self.paint_numbers(origin, shaped, window, cx);
        });
        let ring = self.ring(&places, gap);
        let marks = self.marks(&places, origin, gap);
        let under = self.nodes_under(over.iter().chain(&pointed), &places, &seen, gap);
        let dot = |&n: &usize| self.dot(chart.nodes[n].system, places[n], size(n));
        (
            names,
            OnTop {
                dots: under.iter().map(dot).collect(),
                filled: (filled.into_iter())
                    .filter(|f| under.contains(&f.node))
                    .collect(),
                labels: over,
                pointed,
                rings,
                own,
                ring,
                marks,
            },
        )
    }

    /// The systems whose dots `labels` cover and must not dim.
    fn nodes_under<'a>(
        &self,
        labels: impl Iterator<Item = &'a Label>,
        places: &[XY],
        seen: &[usize],
        gap: f32,
    ) -> Vec<usize> {
        let mut covered = Taken::default();
        (labels.flat_map(Label::areas)).for_each(|area| covered.add(area));
        let inside = shows_inside(gap);
        let dimmed = |&n: &usize| {
            let system = self.chart.nodes[n].system;
            // Nor an empty ring, or what's in the circle.
            let speaks = self.speaks(system)
                || self.own.contains_key(&system)
                || (inside && self.painted.inside(system).is_some());
            speaks && !covered.is_free(square(places[n], self.radius_of(system, gap)))
        };
        seen.iter().copied().filter(dimmed).collect()
    }

    /// How much further the ships around a system go than its glow.
    fn room_for_ships(&self, system: usize, gap: f32) -> f32 {
        let ships = self.intel.get(&system).is_some_and(|i| !i.ships.is_empty());
        match ships && self.ships_around && gap >= CLOSE {
            true => PAST_SHIPS,
            false => 0.0,
        }
    }

    /// How much further the rings around a system go than that of a
    /// character: with the one it gets when it's pointed at, as its name
    /// stays where it is then.
    fn room_for_rings(&self, system: usize, gap: f32) -> f32 {
        room_for_rings(self.radius_of(system, gap), self.own_radius(system, gap))
    }

    /// The sign of the wormhole in a system, with how old its report is.
    fn hole(&self, system: usize, shaped: &mut Shaped, window: &Window) -> Option<Hole> {
        let age = self.now - self.wormholes.get(&system)?;
        let (said, ink) = (intel_card::age(age).into(), self.tokens.text_secondary);
        Some(Hole {
            ink: self.wormhole_ink(colors::wormhole_strength(age)),
            said: Some(shaped.shape(said, text::DETAIL, ink, window)),
        })
    }

    fn flag(&self, system: usize, shaped: &mut Shaped, window: &Window) -> Option<Flagged> {
        let inside = self.contested.get(&system)?.inside;
        let said = inside.timer_words().into_iter().next();
        let (sign, ink) = match inside.is_near() {
            true => (Rgb(colors::CONTESTED), self.tokens.text),
            false => (self.tokens.text_secondary, self.tokens.text_secondary),
        };
        Some(Flagged {
            runs: matches!(inside, Inside::Runs(_)),
            ink: sign,
            said: said.map(|said| shaped.shape(said.into(), text::DETAIL, ink, window)),
        })
    }

    fn wormhole_ink(&self, strength: f32) -> Rgb {
        (self.tokens.map_background).mix(Rgb(colors::WORMHOLE), strength)
    }

    fn intel_color(&self, intel: &Intel) -> Hsla {
        color(self.intel_ink(intel))
    }

    fn intel_ink(&self, intel: &Intel) -> Rgb {
        match intel.clear {
            true => self.tokens.positive,
            false if intel.only_friends => self.tokens.friend,
            false => Rgb(colors::age_color(intel.age(self.now))),
        }
    }

    fn paint_rings(&self, places: &[XY], stubs: &[(XY, XY, usize)], gap: f32, window: &mut Window) {
        let t = &self.tokens;
        let around = |r: f32| (r + RING).max(SMALLEST_RING);
        let of = |system: usize| around(self.radius_of(system, gap));
        let mut done = HashSet::new();
        for &(_, system) in self.positions.iter() {
            if !done.insert(system) {
                continue;
            }
            let node = self.chart.node(system).map(|n| (places[n], of(system)));
            let stub = || {
                let stub = stubs.iter().find(|s| s.2 == system)?;
                Some((stub.1, around(radius(gap))))
            };
            if let Some((at, around)) = node.or_else(stub) {
                ring(at, around, 2.0, color(t.primary), window);
            }
        }
        if let Some(Hit::Node(node)) = self.pressed {
            if let Some(at) = places.get(node) {
                let around = of(self.chart.nodes[node].system);
                disc(*at, around + RING, color(t.pressed).opacity(0.6), window);
            }
        }
    }

    /// How far the ring of the player's things in a system goes, if there are
    /// any: around the others it has. Not where ships go around it.
    fn own_radius(&self, system: usize, gap: f32) -> Option<f32> {
        if !self.own.contains_key(&system) || self.room_for_ships(system, gap) > 0.0 {
            return None;
        }
        let r = self.radius_of(system, gap);
        let there = self.positions.iter().any(|(_, s)| *s == system);
        let reported = self.intel.get(&system).is_some_and(|i| !i.only_friends);
        Some(own_ring(r, reported, there))
    }

    /// Where they are: around each system, but one of those that share icons.
    fn own_rings(&self, places: &[XY], seen: &[usize], plates: &[Plate], gap: f32) -> Vec<OwnRing> {
        let others = plates.iter().flat_map(|plate| &plate.group.nodes[1..]);
        let others: HashSet<usize> = others.copied().collect();
        let around = |&n: &usize| {
            let system = self.chart.nodes[n].system;
            let who = self.positions.iter().any(|(_, s)| *s == system);
            Some(OwnRing {
                at: places[n],
                r: self.own_radius(system, gap)?,
                who: who.then(|| (self.radius_of(system, gap) + RING).max(SMALLEST_RING)),
            })
        };
        let alone = seen.iter().filter(|n| !others.contains(n));
        alone.filter_map(around).collect()
    }

    /// Around the system pointed at.
    fn ring(&self, places: &[XY], gap: f32) -> Option<(XY, f32, Hsla)> {
        let at = *places.get(self.hovered?)?;
        // Its popup, or being picked, marks it already.
        let system = self.chart.nodes[self.hovered?].system;
        let marked = self.hovered == self.picked || self.linked.iter().any(|l| l.system == system);
        let size = (self.radius_of(system, gap) + RING).max(SMALLEST_RING);
        let size = size.max(self.own_radius(system, gap).unwrap_or_default()) + RING;
        (!marked).then(|| (at, size, color(self.tokens.text_secondary)))
    }

    /// Of the systems with a popup, then of the one picked, also while its
    /// card has no room.
    fn marks(&self, places: &[XY], (left, top): XY, gap: f32) -> Vec<Mark> {
        let t = &self.tokens;
        let link = |system: usize| self.linked.iter().find(|l| l.system == system);
        let mark = |node: usize| {
            let at = *places.get(node)?;
            let system = self.chart.nodes[node].system;
            let picked = Some(node) == self.picked;
            let r = self.radius_of(system, gap);
            let half = clearance(r, gap, self.room_for_ships(system, gap) > 0.0);
            let link = link(system);
            let seen = link.map_or(1.0, |l| l.left);
            let (width, ink) = match picked {
                true => (PICKED_MARK, t.text_strong),
                false => (MARK, t.text),
            };
            let to = link.and_then(|l| {
                let ((a, b), (c, d)) = l.area;
                leader(at, half, ((a + left, b + top), (c + left, d + top)))
            });
            Some(Mark {
                at,
                half,
                width,
                ink: color(ink).opacity(seen),
                edge: color(t.map_background).opacity(PLATE * seen),
                leader: to,
            })
        };
        let popups = self.linked.iter().filter_map(|l| self.chart.node(l.system));
        let popups = popups.filter(|n| Some(*n) != self.picked);
        popups.chain(self.picked).filter_map(mark).collect()
    }

    /// The name of node `n` and what's said of it, or `all` there is to say
    /// if it's pointed at.
    #[allow(clippy::too_many_arguments)]
    fn label(
        &self,
        n: usize,
        all: bool,
        at: XY,
        gap: f32,
        pilots: &HashMap<usize, Vec<&str>>,
        shaped: &mut Shaped,
        window: &Window,
    ) -> Label {
        let t = &self.tokens;
        let system = self.chart.nodes[n].system;
        let picked = Some(n) == self.picked;
        let intel = self.intel.get(&system);
        // What's read again every few seconds would never be old: only what
        // was reported says more by itself.
        let said = match self.eyes.contains_key(&system) {
            true => self.news.get(&system),
            false => intel,
        };
        let new = said.is_some_and(|i| i.age(self.now) == Age::New);
        let (mut name, security) = self.name(system, shaped, window);
        if self.is_on_way(system) {
            let said = self.data.systems[system].name.clone().into();
            name = shaped.shape(said, text::DETAIL, t.text_strong, window);
        }
        let mut lines = vec![vec![name, security]];
        let mut least = 1;
        let mut say_all = |said: Vec<(SharedString, Rgb)>, shaped: &mut Shaped| {
            let shape = |(text, ink)| shaped.shape(text, text::DETAIL, ink, window);
            lines.push(said.into_iter().map(shape).collect());
        };
        let faces = self.faces.get(&system).map_or(&[][..], Vec::as_slice);
        let faces = &faces[..faces.len().min(own::FACES)];
        let mut in_line = Vec::new();
        if let Some(names) = pilots
            .get(&system)
            // From afar they're on a plate.
            .filter(|_| gap >= NAMES || all)
        {
            // Their line is the one after the name.
            in_line = faces.to_vec();
            let more = match faces.len() {
                0 => names.len() - 1,
                shown => names.len() - shown,
            };
            let more = (more > 0).then(|| format!("+{more}"));
            // One has the name by it; of more, portraits say it shorter.
            let first = (faces.len() < 2).then(|| names[0].to_string());
            let said: Vec<String> = first.into_iter().chain(more).collect();
            let said = Some(said.join(" ")).filter(|s| !s.is_empty());
            let said = said.map(|said| (said.into(), t.primary));
            say_all(said.into_iter().collect(), shaped);
            least += 1;
        }
        // The mark after the name says it, with its age.
        let hole = self.wormholes.contains_key(&system);
        let told = intel.map_or(&[][..], |i| &i.lines[..]).iter();
        let told: Vec<_> = told
            .filter(|l| !hole || *l != "Wormhole")
            .cloned()
            .collect();
        let more_than_a_hole =
            |i: &&Intel| !hole || i.clear || i.crowd.said().is_some() || !told.is_empty();
        if let Some(intel) = intel.filter(more_than_a_hole) {
            least += 1;
            let ago = ago(self.now - intel.time);
            // What there is in a word: how many, or the first thing said
            // when nobody counted.
            let (what, rest) = match (intel.clear, intel.crowd.said(), &told[..]) {
                (true, ..) => ("Clear".to_string(), &[][..]),
                (_, None, lines) if intel.crowd.friends > 0 => {
                    // A camp, with nobody seen but friends.
                    let camp = lines.iter().find(|l| !l.ends_with("(friendly)"));
                    (camp.cloned().unwrap_or_else(|| "Intel".into()), lines)
                }
                (_, Some(count), lines) => (count, lines),
                (_, None, [first, rest @ ..]) => (first.clone(), rest),
                (_, None, []) => ("Intel".into(), &[][..]),
            };
            let said = format!("{what}, {ago}");
            let mut said = vec![(said.into(), self.intel_ink(intel))];
            let friends = intel.crowd.friendly().filter(|_| !intel.only_friends);
            said.extend(friends.map(|friends| (friends.into(), t.friend)));
            say_all(said, shaped);
            // The card has the rest of the system picked.
            if (new || all) && !picked {
                let more = rest.iter().filter(|line| **line != what);
                for line in more.take(INTEL_LINES) {
                    for line in intel::fit(line, INTEL_WIDTH, all) {
                        say_all(vec![(line.into(), t.text)], shaped);
                    }
                }
            }
        }
        // Its flag says it short, and its card all.
        let contest = self.contested.get(&system).filter(|_| all && !picked);
        if let Some(contest) = contest {
            say_all(vec![(contest.says.clone().into(), t.text)], shaped);
        }
        // The card says it of the system picked.
        for to in self.bridges.from(system).filter(|_| all && !picked) {
            let to = format!("Ansiblex to {}", self.data.systems[to].name);
            say_all(vec![(to.into(), t.map_bridge)], shaped);
        }
        let mut together = 0;
        let mut ores: Vec<Ore> = Vec::new();
        let afar = self.notes_afar && picked || (self.notes_afar || self.says_inside) && all;
        if gap >= NOTES || afar {
            for note in (self.notes)(system, all && !picked) {
                let ink = match note.stands_out {
                    true => t.text,
                    false => t.text_secondary,
                };
                say_all(vec![(note.text.into(), ink)], shaped);
                together += 1;
                let ore = note.ore.and_then(|(ore, gone)| {
                    let ore = self.ores.get(&ore)?.clone();
                    Some((ore, gone))
                });
                ores.push(ore);
            }
        }
        // One without a picture is in line with the others.
        let first = lines.len() - ores.len();
        let any = ores.iter().any(|ore| ore.is_some());
        let ores = ores.into_iter().enumerate().filter(|_| any);
        let ores = ores.map(|(i, ore)| (first + i, ore)).collect();
        // Up close, what matters is never left out for a neighbour; from
        // afar there may be fights everywhere.
        let matters = intel.is_some() || pilots.contains_key(&system);
        // All New Eden has too many timers close together for that.
        let timed = self.has_timer(system) && self.chart.kind != Kind::NewEden;
        let always = picked || timed || (matters && gap >= NAMES);
        let eye = self.eyes.get(&system).copied();
        // One that sees somebody has the colour of what it sees.
        let ink = |eye| match (eye, intel) {
            (Eye::Hostiles, Some(intel)) => self.intel_ink(intel),
            _ => eyes::eye_ink(eye, t),
        };
        let marked = eye.is_some() || self.has_sign(system);
        let on_top = new || always || marked || !faces.is_empty() || self.has_timer(system);
        let mut label = Label::new(at, lines, on_top).with_eye(eye.map(|e| (e, ink(e))));
        label.faces = (1, in_line);
        label.ores = ores;
        label.wormhole = self.hole(system, shaped, window);
        label.flag = self.flag(system, shaped, window);
        label.measure();
        let own = self.own.get(&system).into_iter().flatten();
        label.wants = own.map(|(own, _)| *own).collect();
        if gap < NAMES && !all {
            label.wants.clear();
        }
        label.system = Some(system);
        // Nobody can call out a system without its name.
        label.always = always || self.is_on_way(system);
        label.under =
            (self.rows.as_ref()).is_some_and(|rows| rows.is_narrow(gap / self.chart.spacing));
        label.aside = self.room_for_ships(system, gap) + self.room_for_rings(system, gap);
        label.least = least;
        label.together = together;
        label
    }

    #[allow(clippy::too_many_arguments)]
    fn labels(
        &self,
        places: &[XY],
        seen: &[usize],
        stubs: &[(XY, XY, usize)],
        regions: &[(u32, XY)],
        lines: &Taken,
        gap: f32,
        map: Area,
        shaped: &mut Shaped,
        window: &Window,
    ) -> (Vec<Label>, Option<Label>, Vec<Plate>) {
        let t = &self.tokens;
        let pilots = own::there(&self.positions);
        let r = radius(gap);
        let size = |node: usize| self.radius_of(self.chart.nodes[node].system, gap);
        let mut labels: Vec<(XY, Label)> = Vec::new();
        // Placed as if nothing was pointed at, so that names stay put under
        // the pointer. Then the one pointed at says all there is to say.
        let mut short = None;
        let mut pointed = None;
        for &n in seen {
            let system = self.chart.nodes[n].system;
            // Its name comes once it's there.
            if self.seen_of(system) < 1.0 {
                continue;
            }
            // The popup says it. Of one that's under a popup, a name beside
            // that would belong to nothing.
            let (x, y) = (places[n].0 - self.origin.0, places[n].1 - self.origin.1);
            let said = |l: &Linked| l.system == system || contains(l.area, (x, y));
            if self.linked.iter().any(said) {
                continue;
            }
            if Some(n) == self.hovered {
                let mut label = self.label(n, true, places[n], gap, &pilots, shaped, window);
                label.own = std::mem::take(&mut label.wants);
                label.measure();
                pointed = Some((n, label));
            }
            let is_new = |i: &&Intel| i.age(self.now) == Age::New;
            // On New Eden from afar, only what's newly reported: a watched
            // system is read again all the time, and stays.
            let new_eden = self.chart.kind == Kind::NewEden;
            let said = if new_eden { &self.news } else { &self.intel };
            let new = said.get(&system).filter(is_new).is_some();
            // A timer is what one looks for: with its name from afar too.
            let named = new || self.has_timer(system);
            let far = gap < NAMES && !named && Some(n) != self.picked;
            // Without its name, an eye or a wormhole still says enough; not among the
            // names of regions, where the rings are what counts.
            let marked = self.eyes.contains_key(&system) || self.has_sign(system);
            if far && (new_eden || !marked) {
                continue;
            }
            let mut label = self.label(n, false, places[n], gap, &pilots, shaped, window);
            if far {
                label.only_marks();
            }
            labels.push((places[n], label));
        }
        for &(_, end, system) in stubs {
            let (name, security) = self.name(system, shaped, window);
            let id = self.data.systems[system].region;
            let region = self.data.region(id).map_or("", |r| r.name.as_str());
            let region = region.to_string().into();
            let region = shaped.shape(region, text::DETAIL, t.text_secondary, window);
            let eye = self.eyes.get(&system).map(|&e| (e, eyes::eye_ink(e, t)));
            let lines = vec![vec![name, security], vec![region]];
            let mut label = Label::new(end, lines, false).with_eye(eye);
            label.wormhole = self.hole(system, shaped, window);
            label.flag = self.flag(system, shaped, window);
            label.measure();
            (label.region, label.end) = (Some(id), Some(end));
            labels.push((end, label));
        }
        // Those that must be there choose first, the longest last: it can
        // be shortened. Then those that say the most: who and what is
        // there. The rest as they come, so that they stay put while the
        // map moves.
        labels.sort_by_key(|(_, l)| {
            let lines = l.lines.len() as i32;
            // A mark alone goes before the names of other regions' systems.
            let first = (!l.always, !l.on_top, l.lone);
            (first, if l.always { lines } else { -lines })
        });
        let mut taken = Taken::default();
        let mut beside = Taken::default();
        let popups = self.linked.iter().map(|l| l.area);
        for (a, b) in popups.chain(self.beside.iter().copied()) {
            let (x, y) = self.origin;
            let area = ((a.0 + x, a.1 + y), (b.0 + x, b.1 + y));
            taken.add(area);
            beside.add(area);
        }
        // The lines to the popups.
        for mark in self.marks(places, self.origin, gap) {
            let half = mark.half;
            let ((ax, ay), (bx, by)) = mark.leader.unwrap_or((mark.at, mark.at));
            let line = (
                (ax.min(bx) - 2.0, ay.min(by) - 2.0),
                (ax.max(bx) + 2.0, ay.max(by) + 2.0),
            );
            let (x, y) = mark.at;
            for area in [line, ((x - half, y - half), (x + half, y + half))] {
                taken.add(area);
                beside.add(area);
            }
        }
        if gap >= NAMES {
            for &n in seen {
                let system = self.chart.nodes[n].system;
                let ringed = pilots.contains_key(&system) || self.intel.contains_key(&system);
                let around = if ringed { size(n) + RING } else { size(n) };
                let around = around.max(self.own_radius(system, gap).unwrap_or_default());
                taken.add(square(places[n], around + self.room_for_ships(system, gap)));
            }
            stubs
                .iter()
                .for_each(|(_, end, _)| taken.add(square(*end, r)));
        }
        // From afar too, unless names of regions need the room: those are
        // the names there then. Off those that speak, and off the rest if
        // there's room.
        let mut dots = Taken::default();
        for &n in seen.iter().filter(|_| gap < NAMES && regions.is_empty()) {
            match self.speaks(self.chart.nodes[n].system) {
                true => taken.add(square(places[n], size(n))),
                false => dots.add(square(places[n], size(n) + DOT_AIR)),
            }
        }
        for &(_, end, _) in stubs.iter().filter(|_| gap < NAMES) {
            dots.add(square(end, r + DOT_AIR));
        }
        // The rings have to be seen from there.
        let ring = |&n: &usize| {
            let intel = self.intel.get(&self.chart.nodes[n].system)?;
            (!intel.only_friends).then(|| (places[n], glow_radius(size(n)) + INTEL_GAP))
        };
        let glows: Vec<Ring> = seen.iter().filter_map(ring).collect();
        for &(at, around) in glows.iter().filter(|_| gap < NAMES) {
            dots.add(square(at, around));
        }
        // So do those of the player's things.
        for &n in seen.iter().filter(|_| gap < NAMES) {
            if let Some(around) = self.own_radius(self.chart.nodes[n].system, gap) {
                dots.add(square(places[n], around + 1.0));
            }
        }
        // What an eye alone keeps off, and those with a ring.
        let mut eye_dots = Taken::default();
        let mut ringed = HashSet::new();
        for &n in seen {
            let ((x, y), system) = (places[n], self.chart.nodes[n].system);
            eye_dots.add(square((x, y), size(n)));
            if pilots.contains_key(&system) || self.intel.contains_key(&system) {
                ringed.insert((x.to_bits(), y.to_bits()));
            }
        }
        labels.retain_mut(|(at, label)| {
            let r = (label.system).map_or(r, |system| self.radius_of(system, gap));
            let mut placed = !label.lone && label.place(*at, r, &mut taken, &dots, &beside);
            let marked = label.lone
                || label.eye.is_some()
                || label.wormhole.is_some()
                || label.flag.is_some();
            if !placed && marked && label.region.is_none() {
                label.only_marks();
                let ringed = ringed.contains(&(at.0.to_bits(), at.1.to_bits()));
                let far = if ringed { glow_radius(r) } else { r };
                label.place_eye(*at, far, &mut taken, &eye_dots);
                placed = true;
            }
            // The longer one is there instead.
            let is_pointed = pointed.as_ref().is_some_and(|(n, _)| places[*n] == *at);
            if placed && is_pointed && label.region.is_none() {
                short = Some(label.spot);
                label.behind = true;
            }
            placed
        });
        for (_, label) in &mut labels {
            label.add_own(&mut taken, &dots);
        }
        // The systems whose name had room for the icons.
        let with_own = labels.iter().filter(|(_, label)| !label.own.is_empty());
        let with_own: HashSet<usize> = with_own.filter_map(|(_, label)| label.system).collect();
        let picked = self.picked.map(|n| self.chart.nodes[n].system);
        // The icons of all come first: labels never cost another's.
        for labelled in [false, true] {
            if labelled && !self.site_labels {
                break;
            }
            for (_, label) in &mut labels {
                // Not from afar.
                let near = gap >= NAMES || label.system == picked;
                let Some(system) = label.system.filter(|_| near && !label.lone) else {
                    continue;
                };
                if !labelled {
                    if let Some(sites) = self.sites_of(system, label, None, shaped, window) {
                        label.add_sites(sites, &BOTH, &mut taken, &dots);
                    }
                    continue;
                }
                for (most, side) in ways_to_name(label.together > 0) {
                    let sites = self.sites_of(system, label, Some(most), shaped, window);
                    let added = |sites| label.add_sites(sites, &[side], &mut taken, &dots);
                    if sites.is_none_or(added) {
                        break;
                    }
                }
            }
        }
        // Who holds them comes last: it's only the logo in words.
        for (_, label) in labels.iter_mut().filter(|_| gap >= HOLDERS) {
            let holder = label.system.and_then(|system| (self.holder)(system));
            if let Some(holder) = holder {
                let (said, ink) = (mining::cut(&holder, HOLDER).into(), t.text_secondary);
                label.add_line(shaped.shape(said, text::DETAIL, ink, window), &mut taken);
            }
        }
        // The longer one in its place has them as it had.
        let behind = labels.iter().find(|(_, label)| label.behind);
        let behind = behind.and_then(|(_, label)| label.sites.as_ref());
        let behind = behind.map(|sites| (sites.named, sites.at.1));
        let short_at = labels.iter().find(|(_, label)| label.behind);
        let short_at = short_at.map_or(0.0, |(_, label)| label.at.1);
        labels.retain(|(_, label)| !label.behind);
        let mut labels: Vec<Label> = labels.into_iter().map(|(_, label)| label).collect();
        // From afar, the regions instead of the systems: off the intel if
        // there's room near, as its ring would be cut, and off what
        // `speaks`.
        let mut rings = Taken::default();
        for &n in seen.iter().filter(|_| gap < NAMES) {
            let system = self.chart.nodes[n].system;
            let reported = self.intel.contains_key(&system);
            if reported || self.speaks(system) {
                let around = if reported {
                    glow_radius(size(n)) + INTEL_GAP
                } else {
                    size(n)
                };
                let ((x, y), r) = (places[n], around);
                rings.add(((x - r, y - r), (x + r, y + r)));
            }
        }
        let groups = self.groups(places, gap, &pilots, &with_own);
        // Assets are in many places: the names stay where they are for them.
        let first = groups.iter().filter(|g| !g.is_assets());
        let first: Vec<usize> = first.flat_map(|g| g.nodes.iter().copied()).collect();
        let heads: HashSet<usize> = groups.iter().map(|g| g.nodes[0]).collect();
        let around = |n: usize| {
            let own = heads.contains(&n);
            let own = own.then(|| self.own_radius(self.chart.nodes[n].system, gap));
            square(
                places[n],
                own.flatten().unwrap_or(size(n).max(MARKED)) + 1.0,
            )
        };
        let mut marked = Taken::default();
        for &n in &first {
            marked.add(around(n));
        }
        // The names that tell where something is come first, then what it is,
        // then the other names, and assets where there's room left.
        let region_of = |n: usize| self.data.systems[self.chart.nodes[n].system].region;
        let told: HashSet<u32> = first.iter().map(|&n| region_of(n)).collect();
        let mut plates = Vec::new();
        for tells in [true, false] {
            for &(region, middle) in regions.iter().filter(|_| gap < NAMES) {
                if told.contains(&region) != tells {
                    continue;
                }
                let name =
                    self.region_name(region, middle, &taken, &rings, &marked, shaped, window);
                if let Some(label) = name {
                    taken.add(label.area());
                    labels.push(label);
                }
            }
            let these = || groups.iter().filter(|g| g.is_assets() != tells);
            for &n in these().flat_map(|g| &g.nodes) {
                taken.add(around(n));
            }
            for group in these().filter(|g| seen.contains(&g.nodes[0])) {
                let way = InTheWay {
                    taken: &taken,
                    rings: &glows,
                    dots: (gap >= APART).then_some(&eye_dots),
                    gates: lines,
                };
                let plate = self.plate(
                    group.clone(),
                    (size(group.nodes[0]), gap),
                    &way,
                    shaped,
                    window,
                );
                taken.add(plate.area);
                plates.push(plate);
            }
        }
        // Off the plates, or at least off its own.
        let pointed = pointed.map(|(n, mut label)| {
            let (mut all, mut its) = (beside.clone(), beside.clone());
            for plate in &plates {
                all.add(plate.area);
                if plate.group.nodes.contains(&n) {
                    its.add(plate.area);
                }
            }
            label.put(places[n], size(n), short, map, &[&all, &its, &beside]);
            // The card has what the others say here.
            if let Some((named, y)) = behind.filter(|_| Some(n) == self.picked) {
                let system = self.chart.nodes[n].system;
                let nothing = Taken::default();
                if let Some(sites) = self.sites_of(system, &label, named, shaped, window) {
                    label.add_sites(sites, &BOTH, &mut Taken::default(), &nothing);
                }
                // Over the name, if they were.
                let top = label.at.1;
                if let Some(sites) = label.sites.as_mut().filter(|_| y < short_at) {
                    sites.at.1 = top - sites.size().1;
                }
            }
            label
        });
        (labels, pointed, plates)
    }

    /// What's on plates, by where it is on screen: all of it from afar, and
    /// up close the icons that had no room by their system's name.
    fn groups(
        &self,
        places: &[XY],
        gap: f32,
        pilots: &HashMap<usize, Vec<&str>>,
        with_own: &HashSet<usize>,
    ) -> Vec<plates::Group> {
        let far = gap < NAMES;
        // Its popup is there instead of its name, and says it.
        let said =
            |system| with_own.contains(&system) || self.linked.iter().any(|l| l.system == system);
        let there = self.chart.nodes.iter().zip(places).enumerate();
        let there = there.map(|(n, (node, at))| {
            let who = pilots.get(&node.system).filter(|_| far && self.portraits);
            let who = who.map(|names| (Sign::Characters, names.len()));
            let own = self
                .own
                .get(&node.system)
                .filter(|_| far || !said(node.system));
            let own = own.into_iter().flatten();
            let own = own.map(|&(own, count)| (Sign::Own(own), count));
            (
                n,
                *at,
                who.into_iter().chain(own).collect::<plates::Signs>(),
            )
        });
        let there: Vec<plates::There> = there.filter(|(_, _, signs)| !signs.is_empty()).collect();
        let within = match shares_plates(self.chart.kind, gap) {
            true => TOGETHER,
            false => 0.0,
        };
        plates::groups(&there, within)
    }

    /// The plate of a group, where there's room. `r` is a system's radius.
    fn plate(
        &self,
        group: plates::Group,
        (r, gap): (f32, f32),
        way: &InTheWay,
        shaped: &mut Shaped,
        window: &Window,
    ) -> Plate {
        let t = &self.tokens;
        let system = self.chart.nodes[group.nodes[0]].system;
        let faces = self.faces.get(&system).filter(|_| {
            // Of several systems they'd be too many.
            self.chart.kind != Kind::NewEden && group.nodes.len() == 1
        });
        let faces = faces.into_iter().flatten().take(own::FACES);
        let faces: Vec<Face> = faces.cloned().collect();
        let count = |&(sign, n): &(Sign, usize)| {
            let said = match sign {
                Sign::Characters if !faces.is_empty() => {
                    let more = n.saturating_sub(faces.len());
                    (more > 0).then(|| format!("+{more}"))
                }
                // That there are any is all it says.
                Sign::Own(Own::Assets) => None,
                _ => (n > 1).then(|| n.to_string()),
            };
            said.map(|said| (said, sign.ink(t)))
        };
        let counts = group.signs.iter().map(count).collect::<Vec<_>>();
        let counts = counts.into_iter().map(|said| {
            said.map(|(said, ink)| {
                [ink, t.map_background]
                    .map(|ink| shaped.shape(said.clone().into(), text::COUNT, ink, window))
            })
        });
        let has_ring = way.rings.iter().any(|(at, _)| *at == group.at);
        let r = match self.positions.iter().any(|(_, s)| *s == system) {
            _ if has_ring => glow_radius(r) + INTEL_GAP,
            true => (r + RING).max(SMALLEST_RING),
            false => r,
        } + self.room_for_ships(system, gap);
        let r = r.max(self.own_radius(system, gap).unwrap_or_default());
        let mut plate = Plate {
            counts: counts.collect(),
            faces,
            area: (group.at, group.at),
            group,
            r,
        };
        plate.area = plates::place(plate.group.at, r, plate.size(), way);
        plate
    }

    /// A region's name near its middle: off the `rings`, and what's `marked`,
    /// if there's room.
    #[allow(clippy::too_many_arguments)]
    fn region_name(
        &self,
        region: u32,
        (x, y): XY,
        taken: &Taken,
        rings: &Taken,
        marked: &Taken,
        shaped: &mut Shaped,
        window: &Window,
    ) -> Option<Label> {
        let name = self.data.region(region).map_or("", |r| r.name.as_str());
        let t = &self.tokens;
        let ink = t.text_strong;
        let name = shaped.shape(name.to_string().into(), text::BODY, ink, window);
        let mut label = Label::new((x, y), vec![vec![name]], false);
        label.region = Some(region);
        // From afar they're counted: a sign each would hide the map.
        let there = self.wormholes.keys();
        let there = there.filter(|&&s| self.data.systems[s].region == region);
        let count = there.count();
        if count > 0 {
            let said = count.to_string().into();
            label.wormhole = Some(Hole {
                ink: self.wormhole_ink(1.0),
                said: Some(shaped.shape(said, text::DETAIL, t.text, window)),
            });
            label.measure();
        }
        let (w, h) = label.size;
        let near = [0.0, -1.0, 1.0];
        let further = [0.0, -1.0, 1.0, -2.0, 2.0];
        let mut free = |downs: &[f32], sides: &[f32], off: &[&Taken]| {
            sides.iter().any(|side| {
                downs.iter().any(|down| {
                    label.at = (x - w / 2.0 + side * w / 2.0, y - h / 2.0 + down * h);
                    let area = label.area();
                    taken.is_free(area) && off.iter().all(|t| t.is_free(area))
                })
            })
        };
        let there = free(&further, &near, &[rings, marked])
            || free(&further, &near, &[rings])
            || free(&near, &[0.0], &[]);
        there.then_some(label)
    }

    /// The icons for under the name of `system`, and how many are neither
    /// among them nor in the words of its `label`; `named`, each with its
    /// site's name, of so many characters at most.
    fn sites_of(
        &self,
        system: usize,
        label: &Label,
        named: Option<usize>,
        shaped: &mut Shaped,
        window: &Window,
    ) -> Option<Sites> {
        let mut icons = (self.icons)(system);
        // The words go all together where there's no room.
        if label.together > 0 {
            icons.in_words = 0;
        }
        let (shown, more) = match named {
            Some(_) => icons.with_labels(),
            None => (icons.shown.len(), icons.more + icons.in_words),
        };
        let ink = self.tokens.text;
        let all = self.sites.get(&system);
        let mut name = |i: usize, most| {
            let name = all
                .and_then(|sites| sites.get(i))
                .map_or("", |s| s.name.as_str());
            let said = mining::cut(name, most).into();
            shaped.shape(said, text::DETAIL, ink, window)
        };
        let ores = icons.shown.iter().take(shown);
        let ores = ores.filter(|(_, ore)| self.ores.contains_key(ore));
        let names = ores.clone().filter_map(|(i, _)| Some(name(*i, named?)));
        let names = names.collect();
        let ores = ores.filter_map(|(i, ore)| Some((*i, self.ores.get(ore)?.clone())));
        let ores: Vec<(usize, Arc<RenderImage>)> = ores.collect();
        let ink = self.tokens.text_secondary;
        let more = (more > 0 && !ores.is_empty())
            .then(|| shaped.shape(format!("+{more}").into(), text::DETAIL, ink, window));
        (!ores.is_empty()).then_some(Sites {
            at: label.at,
            ores,
            names,
            named,
            more,
        })
    }

    fn name(
        &self,
        system: usize,
        shaped: &mut Shaped,
        window: &Window,
    ) -> (ShapedLine, ShapedLine) {
        if let Some(done) = shaped.names.get(&system) {
            return done.clone();
        }
        let s = &self.data.systems[system];
        let font = shaped.font.clone();
        let shape = |said: String, ink| shape(said.into(), &font, text::DETAIL, ink, window);
        let security = colors::rounded_security(s.security);
        let done = (
            shape(s.name.clone(), self.tokens.text),
            shape(format!("{security:.1}"), Rgb(security_color(s.security))),
        );
        shaped.names.insert(system, done.clone());
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_no_longer_drawn_is_forgotten() {
        let mut lines = Recent::default();
        assert_eq!(lines.get("Jita", || 1), 1);
        assert_eq!(lines.get("3 hostiles, 1s", || 2), 2);
        lines.next_frame();
        // Kept, and made once, for as long as it's drawn.
        assert_eq!(lines.get("Jita", || 10), 1);
        assert_eq!(lines.get("Jita", || 10), 1);
        assert_eq!(lines.get("3 hostiles, 2s", || 3), 3);
        lines.next_frame();
        assert_eq!(lines.get("Jita", || 10), 1);
        assert_eq!(lines.get("3 hostiles, 1s", || 4), 4);
        assert_eq!((lines.now.len(), lines.before.len()), (2, 1));
    }

    #[test]
    fn gates_leave_room_for_systems() {
        assert_eq!(
            shorten((0.0, 0.0), (100.0, 0.0), 10.0),
            ((10.0, 0.0), (90.0, 0.0))
        );
        // Too short to cut.
        assert_eq!(
            shorten((0.0, 0.0), (30.0, 0.0), 10.0),
            ((0.0, 0.0), (30.0, 0.0))
        );
    }

    #[test]
    fn gates_blend_only_where_it_shows() {
        let (green, orange) = (Rgb(0x00FF00), Rgb(0xFF8000));
        assert_eq!(blend((green, green), 100.0), (green, None));
        assert_eq!(blend((green, orange), 100.0), (green, Some(orange)));
        // From afar: the one between them.
        assert_eq!(blend((green, orange), 10.0), (Rgb(0x80C000), None));
    }

    #[test]
    fn names_go_where_there_is_room() {
        let mut taken = Taken::default();
        let beside = Taken::default();
        let mut label = |at: XY, always| {
            let mut label = Label::new(at, vec![], false);
            label.always = always;
            label.size = (80.0, 15.0);
            label
                .place(at, 5.0, &mut taken, &beside, &beside)
                .then_some(label.at)
        };
        let first = label((100.0, 100.0), false).unwrap();
        assert!(first.0 > 100.0 && first.1 > 100.0);
        let mut places = vec![first];
        while let Some(at) = label((100.0, 100.0), false) {
            places.push(at);
            assert!(places.len() < 11);
        }
        assert!((4..=8).contains(&places.len()));
        assert!(places[1].1 < 100.0 && places[2].0 < 20.0);
        // Over them all, if it has to.
        assert_eq!(label((100.0, 100.0), true), Some(first));
        assert!(label((400.0, 100.0), false).is_some());
    }

    #[test]
    fn names_keep_off_dots_if_they_can() {
        let (none, mut dots) = (Taken::default(), Taken::default());
        let place = |dots: &Taken| {
            let mut label = Label::new((100.0, 100.0), vec![], false);
            label.size = (80.0, 15.0);
            let placed = label.place((100.0, 100.0), 5.0, &mut Taken::default(), dots, &none);
            placed.then_some(label.at)
        };
        let usual = place(&dots).unwrap();
        // A neighbour where it goes otherwise.
        dots.add(((140.0, 105.0), (150.0, 115.0)));
        let other = place(&dots).unwrap();
        assert_ne!(other, usual);
        assert!(dots.is_free((other, (other.0 + 80.0, other.1 + 15.0))));
        // All around: where it covers the fewest, rather than no name.
        dots.add(((0.0, 0.0), (300.0, 300.0)));
        assert_eq!(place(&dots), Some(other));
        // The big one is in many squares, and is still one.
        assert_eq!(dots.count(((10.0, 10.0), (290.0, 290.0))), 2);
        assert_eq!(dots.count(((10.0, 10.0), (90.0, 90.0))), 1);
    }

    #[test]
    fn a_dot_is_picked_before_the_name_over_it() {
        let (dot, name) = (Hit::Node(3), Hit::Region(7));
        let pick = |far: f32, name| dot_or_name(Some((dot, far)), name, 5.0);
        // On it, or very near.
        assert_eq!(pick(0.0, Some(name)), Some(dot));
        assert_eq!(pick(8.0, Some(name)), Some(dot));
        // The name where it covers no dot; without one, the dot nearby.
        assert_eq!(pick(11.0, Some(name)), Some(name));
        assert_eq!(pick(11.0, None), Some(dot));
        assert_eq!(pick(REACH + 1.0, None), None);
        assert_eq!(dot_or_name(None, Some(name), 5.0), Some(name));
    }

    #[test]
    fn a_press_under_a_name_picks_the_system_there() {
        let data = crate::eve_data::universe();
        let id = data.regions.iter().find(|r| r.name == "Catch").unwrap().id;
        let chart = Chart::new(data, Kind::Region(id));
        let mut lens = Lens {
            origin: (30.0, 40.0),
            size: (1200.0, 800.0),
            ..Default::default()
        };
        let node = chart.node(data.find("HED-GP").unwrap()).unwrap();
        let (x, y) = (lens.camera(&chart)).to_screen(chart.nodes[node].at, 1200.0, 800.0);
        let (x, y) = (x + 30.0, y + 40.0);
        // A name over the dot, and the end of a gate further on.
        lens.names.regions = vec![(7, ((x - 40.0, y - 15.0), (x + 40.0, y + 15.0)))];
        lens.names.ends = vec![(8, (x + 30.0, y))];
        let hit = |x, y| lens.hit(pt((x, y)), &chart);
        assert_eq!(hit(x, y), Some(Hit::Node(node)));
        assert_eq!(hit(x + 30.0, y), Some(Hit::Region(8)));
        assert_eq!(hit(x + 15.0, y), Some(Hit::Region(7)));
    }

    #[test]
    fn labels_are_shortened_before_they_cover_another() {
        // Room for a line and no more, all around.
        let line = line_height();
        let beside = Taken::default();
        let mut taken = Taken::default();
        taken.add(((0.0, 103.0 + line), (300.0, 400.0)));
        taken.add(((0.0, 0.0), (300.0, 97.0 - line)));
        // And none level with it.
        taken.add(((0.0, 98.0), (300.0, 102.0)));
        let mut label = Label::new((100.0, 100.0), vec![vec![], vec![], vec![]], true);
        label.least = 1;
        assert!(label.place((100.0, 100.0), 5.0, &mut taken, &Taken::default(), &beside));
        assert_eq!(label.lines.len(), 1);
        // What only makes sense together goes as one, with room for a third.
        let mut label = Label::new((100.0, 600.0), vec![vec![]; 4], true);
        (label.least, label.together) = (1, 2);
        let mut taken = Taken::default();
        taken.add(((0.0, 603.0 + 3.0 * line), (300.0, 900.0)));
        taken.add(((0.0, 0.0), (300.0, 597.0 - 3.0 * line)));
        taken.add(((0.0, 598.0), (300.0, 602.0)));
        assert!(label.place((100.0, 600.0), 5.0, &mut taken, &Taken::default(), &beside));
        assert_eq!(label.lines.len(), 2);
    }

    #[test]
    fn a_name_clears_every_ring_of_its_system() {
        let combinations = [(false, false), (false, true), (true, false), (true, true)];
        for r in [RADII.1, ROOMY, ROOMIER, LARGEST] {
            // Without anything of the player's, and pointed at.
            let none = (None, glow_radius(r).max(r + RING + RING));
            let own = combinations.map(|(reported, there)| {
                let own = own_ring(r, reported, there);
                // Its edge, and the ring it gets when it's pointed at.
                (Some(own), (own + 1.0).max(own + RING))
            });
            for (own, outermost) in own.into_iter().chain([none]) {
                let mut label = Label::new((0.0, 0.0), vec![vec![]], true);
                label.size = (70.0, line_height());
                label.aside = room_for_rings(r, own);
                for (x, y) in label.spots((0.0, 0.0), r) {
                    let (w, h) = label.size;
                    // The letters have some air over and under them.
                    let (top, bottom) = (y + 4.0, y + h - 4.0);
                    let (near_x, near_y) = (0f32.clamp(x, x + w), 0f32.clamp(top, bottom));
                    assert!(near_x.hypot(near_y) > outermost, "{r} {own:?}");
                }
            }
        }
    }

    #[test]
    fn a_lot_of_intel_stays_beside_its_system() {
        let ships = "Loki, Sabre, Drake, Tengu, Ishtar, Heron, Stiletto, Hulk, Orca, Skiff";
        let at = (600.0, 300.0);
        let spot = |line: &str, r: f32, gap: f32| {
            // Systems at both sides, as far away as they are at that zoom.
            let mut taken = Taken::default();
            taken.add(square((at.0 + gap, 300.0), r));
            taken.add(square((at.0 - gap, 300.0), r));
            let mut label = Label::new(at, vec![vec![]; 4], true);
            label.size = (line.chars().count() as f32 * 6.0, 4.0 * line_height());
            label.aside = PAST_SHIPS;
            let none = Taken::default();
            label.place(at, r, &mut taken, &none, &none);
            label.spot
        };
        for (r, gap) in [(RADII.1, 300.0), (ROOMIER, 300.0), (LARGEST, MAX_GAP)] {
            // All of them went under it, half of them left of it.
            assert_eq!(spot(ships, r, gap), 4);
            let cut = &intel::fit(ships, INTEL_WIDTH, false)[0];
            assert_eq!(spot(cut, r, gap), 0);
        }
    }

    #[test]
    fn who_holds_a_system_is_under_its_name_where_there_is_room() {
        let line = line_height();
        let name = |spot| {
            let mut label = Label::new((100.0, 100.0), vec![vec![]], false);
            (label.size, label.spot) = ((50.0, line), spot);
            label
        };
        let held = ShapedLine::default;
        let mut taken = Taken::default();
        taken.add(name(0).area());
        let mut label = name(0);
        assert!(label.add_line(held(), &mut taken));
        assert_eq!((label.at, label.lines.len()), ((100.0, 100.0), 2));
        // What it took, no other gets; nor is there any over a system.
        assert!(!name(0).add_line(held(), &mut taken));
        assert!(!name(OVER).add_line(held(), &mut Taken::default()));
        // Left of its system, it ends by it.
        let mut left = name(2);
        left.add_line(held(), &mut Taken::default());
        assert_eq!(left.indent(&[]), left.size.0);
        assert_eq!(name(0).indent(&[]), 0.0);
    }

    #[test]
    fn sites_never_cost_a_name_its_place() {
        let ore = || {
            let pixel = image::Frame::new(image::RgbaImage::new(1, 1));
            Arc::new(RenderImage::new([pixel]))
        };
        let sites = |n: usize| Sites {
            at: (0.0, 0.0),
            ores: (0..n).map(|i| (i, ore())).collect(),
            names: Vec::new(),
            named: None,
            more: None,
        };
        let none = Taken::default();
        let label = |spot, sites, taken: &mut Taken| {
            let mut label = Label::new((100.0, 100.0), vec![], false);
            (label.size, label.spot) = ((50.0, 17.0), spot);
            label.add_sites(sites, &BOTH, taken, &none);
            assert_eq!(label.at, (100.0, 100.0));
            label.sites.map(|sites| sites.area())
        };
        let mut taken = Taken::default();
        // Four are wider than the name: away from its system.
        let under = Some(((100.0, 117.0), (178.0, 117.0 + SITE_LINE)));
        assert_eq!(label(0, sites(4), &mut taken), under);
        // What they take, nobody else gets: over it then.
        let over = Some(((72.0, 80.0), (150.0, 80.0 + SITE_LINE)));
        assert_eq!(label(2, sites(4), &mut taken), over);
        // No room: none, rather than some.
        assert_eq!(label(0, sites(2), &mut taken), None);
        // To point at, each by its place in the list.
        let mut there = sites(2);
        there.at = (10.0, 10.0);
        let icons: Vec<_> = there.icons().map(|(i, (at, _))| (i, at)).collect();
        assert_eq!(icons, [(0, (10.0, 11.0)), (1, (30.0, 11.0))]);
        // With what each shows, one under the other.
        there.names = vec![ShapedLine::default(); 2];
        let icons: Vec<_> = there.icons().map(|(i, (at, _))| (i, at)).collect();
        assert_eq!(icons, [(0, (10.0, 11.0)), (1, (10.0, 11.0 + SITE_LINE))]);
        assert_eq!(there.size(), (FACE + PIECE_GAP, 2.0 * SITE_LINE));

        // Labels take the place of the icons where there's room.
        let mut taken = Taken::default();
        let mut label = Label::new((100.0, 100.0), vec![], false);
        label.size = (50.0, 17.0);
        label.add_sites(sites(2), &BOTH, &mut taken, &none);
        label.add_sites(there, &BOTH, &mut taken, &none);
        let there = label.sites.as_ref().expect("they had room");
        assert!(there.names.len() == 2 && there.at == (100.0, 117.0));
        // And leave them alone where there's none.
        let mut taken = Taken::default();
        let mut label = Label::new((100.0, 100.0), vec![], false);
        label.size = (50.0, 17.0);
        taken.add(((100.0, 117.0 + SITE_LINE), (150.0, 200.0)));
        taken.add(((100.0, 50.0), (150.0, 90.0)));
        label.add_sites(sites(2), &BOTH, &mut taken, &none);
        let mut named = sites(2);
        named.names = vec![ShapedLine::default(); 2];
        label.add_sites(named, &BOTH, &mut taken, &none);
        assert!(label.sites.is_some_and(|sites| sites.names.is_empty()));

        // Under the name as long as there's a way, and only there with words.
        let ways = |words| ways_to_name(words).collect::<Vec<_>>();
        let under = [mining::LONGEST, mining::SHORT].map(|most| (most, Side::Under));
        assert_eq!(ways(true), under);
        assert_eq!(ways(false)[..2], under);
        assert!(ways(false)[2..].iter().all(|(_, side)| *side == Side::Over));
    }

    #[test]
    fn labels_that_must_be_there_are_not_under_a_card() {
        let everything = ((-500.0, -500.0), (500.0, 500.0));
        let (mut taken, mut beside) = (Taken::default(), Taken::default());
        taken.add(everything);
        let mut label = Label::new((100.0, 100.0), vec![], true);
        (label.always, label.size) = (true, (80.0, 15.0));
        // A card at the right: left of its system, over whatever is there.
        beside.add(((110.0, 0.0), (400.0, 300.0)));
        assert!(label.place((100.0, 100.0), 5.0, &mut taken, &Taken::default(), &beside));
        assert!(label.at.0 + 80.0 < 100.0);
        // All of it is under something: where it is otherwise.
        beside.add(everything);
        assert!(label.place((100.0, 100.0), 5.0, &mut taken, &Taken::default(), &beside));
        assert!(label.at.0 > 100.0);
    }

    #[test]
    fn what_is_pointed_at_stays_in_the_map() {
        let map = ((0.0, 0.0), (400.0, 300.0));
        let mut beside = Taken::default();
        let put = |at: XY, size: XY, short, beside: &Taken| {
            let mut label = Label::new(at, vec![], true);
            label.size = size;
            label.put(at, 5.0, short, map, &[beside]);
            let ((x, y), (right, bottom)) = label.area();
            assert!(x >= 0.0 && y >= 0.0 && right <= 400.0 && bottom <= 300.0);
            label.at
        };
        // Where the short one is, if it can.
        let (x, y) = put((200.0, 150.0), (100.0, 60.0), Some(3), &beside);
        assert!(x < 100.0 && y < 100.0);
        // Left of it at the right edge, and over it at the bottom.
        assert!(put((380.0, 150.0), (100.0, 60.0), Some(0), &beside).0 < 280.0);
        assert!(put((100.0, 280.0), (100.0, 60.0), Some(0), &beside).1 < 220.0);
        // Only under it, then for no spot at all.
        assert_eq!(put((200.0, 150.0), (390.0, 60.0), None, &beside).0, 5.0);
        assert_eq!(put((150.0, 150.0), (390.0, 60.0), None, &beside).0, 10.0);
        beside.add(((210.0, 0.0), (400.0, 300.0)));
        assert!(put((200.0, 150.0), (100.0, 60.0), Some(0), &beside).0 <= 100.0);
    }

    #[test]
    fn a_name_pointed_at_keeps_off_its_plate() {
        let map = ((0.0, 0.0), (400.0, 300.0));
        let at = (200.0, 150.0);
        let plate = ((212.0, 142.0), (262.0, 158.0));
        let (mut its, mut all) = (Taken::default(), Taken::default());
        its.add(plate);
        all.add(map);
        let put = |beside: &[&Taken]| {
            let mut label = Label::new(at, vec![], true);
            label.size = (80.0, 30.0);
            // Its short one is where the plate is.
            label.put(at, 5.0, Some(6), map, beside);
            crate::map::popup::overlaps(label.area(), plate)
        };
        let none = Taken::default();
        assert!(put(&[&none]));
        assert!(!put(&[&its, &none]));
        // Others have plates all around.
        assert!(!put(&[&all, &its, &none]));
        assert!(put(&[&all, &all]), "there all the same");
    }

    #[test]
    fn a_plate_comes_before_what_is_under_it() {
        let area = ((10.0, 10.0), (50.0, 26.0));
        let assets = |system| (system, Shown::Own(Own::Assets), area);
        let mut lens = Lens::default();
        lens.names.own = vec![assets(3), (4, Shown::Faces, ((60.0, 10.0), (80.0, 26.0)))];
        let there = pt((20.0, 15.0));
        assert_eq!(lens.own(there), Some(assets(3)));
        lens.names.plates = vec![(area, vec![5])];
        assert_eq!(lens.own(there), Some((5, Shown::Plate, area)));
        assert!(!lens.is_shared(there));
        lens.names.plates = vec![(area, vec![5, 6])];
        assert!(lens.is_shared(there) && !lens.is_shared(pt((70.0, 15.0))));
        assert_eq!(lens.own(pt((70.0, 15.0))).unwrap().1, Shown::Faces);
    }

    #[test]
    fn gates_across_the_window_are_seen() {
        let window = Bounds::from_corners(pt((0.0, 0.0)), pt((100.0, 100.0)));
        assert!(touches((-50.0, 50.0), (150.0, 50.0), &window));
        assert!(!touches((-50.0, 50.0), (-10.0, 90.0), &window));
    }

    #[test]
    fn systems_grow_with_the_zoom() {
        assert_eq!(radius(5.0), RADII.0);
        assert_eq!(radius(1000.0), RADII.1);
        assert!(radius(30.0) > radius(20.0));
        // More with something in them, and never in a leap.
        assert_eq!(radius_filled(GROWS), radius(GROWS));
        assert_eq!([radius_filled(90.0), radius_filled(GROWS_ON)], [ROOMIER; 2]);
        assert_eq!(
            [radius_filled(MAX_GAP), radius_filled(1000.0)],
            [LARGEST; 2]
        );
        let mut gap = GROWS_ON;
        while gap < MAX_GAP {
            // Never more than a quarter of the way to the next one.
            assert!(radius_filled(gap) * 2.0 <= gap / 4.0 + 0.01, "{gap}");
            // And a step of the wheel is never a leap.
            let more = radius_filled(gap * 1.34) - radius_filled(gap);
            assert!((0.0..8.0).contains(&more), "{gap}: {more}");
            gap += 1.0;
        }
        // Logos are never drawn larger than they are, nor much smaller.
        for gap in 75..=400 {
            let side = (radius_filled(gap as f32) - LOGO_RING) * 2.0;
            let logo = LOGOS[logo(gap as f32)];
            assert!(side <= logo && logo <= side * 1.6, "{gap}: {side}, {logo}");
        }
        assert!(!shows_inside(GROWS) && shows_inside(NOTES));
    }

    #[test]
    fn a_reported_system_is_as_big_as_one_with_a_number() {
        let (data, types) = (crate::eve_data::universe(), crate::eve_data::types());
        let reported = Intel::new(&[], data, types, &Default::default());
        let (painted, intel) = (Painted::default(), Layer::from([(3, reported)]));
        let of = |system, gap| radius_of(&painted, &intel, system, gap);
        for gap in [90.0, MAX_GAP] {
            assert_eq!([of(3, gap), of(4, gap)], [radius_filled(gap), RADII.1]);
        }
        // From afar all are the same.
        assert_eq!(of(3, GROWS), of(4, GROWS));
    }

    #[test]
    fn what_is_beside_a_system_stays_with_every_filter() {
        let (data, types) = (crate::eve_data::universe(), crate::eve_data::types());
        let reported = Intel::new(&[], data, types, &Default::default());
        let insides = [
            None,
            Some(Inside::Count(0)),
            Some(Inside::Count(12_841)),
            Some(Inside::Holder(Holder::Alliance(1))),
            Some(Inside::Starts(60)),
            Some(Inside::Runs(None)),
        ];
        let layers = [Layer::new(), Layer::from([(0, reported)])];
        for gap in (2..=400).map(|gap| gap as f32) {
            for (inside, intel) in insides
                .iter()
                .flat_map(|i| layers.iter().map(move |l| (i, l)))
            {
                let painted = Painted {
                    inside: vec![*inside],
                    ..Painted::default()
                };
                // Room for it, and the line to the card goes as far or farther.
                let r = radius_of(&painted, intel, 0, gap);
                assert!(r <= widest(gap), "{gap}: {inside:?}");
            }
        }
    }

    #[test]
    fn a_number_is_read_on_every_colour() {
        for fill in colors::filled() {
            let fill = Rgb(fill);
            assert!(number_ink(fill).contrast(fill) >= 4.5, "{fill:?}");
        }
    }

    #[test]
    fn a_big_system_is_picked_to_its_edge() {
        let data = crate::eve_data::universe();
        let id = data.regions.iter().find(|r| r.name == "Catch").unwrap().id;
        let chart = Chart::new(data, Kind::Region(id));
        let mut lens = Lens {
            size: (1200.0, 800.0),
            ..Default::default()
        };
        let system = data.find("HED-GP").unwrap();
        let node = chart.node(system).unwrap();
        let (x, y) = (lens.camera(&chart)).to_screen(chart.nodes[node].at, 1200.0, 800.0);
        let at = pt((x - 17.0, y));
        assert_eq!(lens.hit(at, &chart), None);
        lens.names.grown = [(system, LARGEST)].into();
        assert_eq!(lens.hit(at, &chart), Some(Hit::Node(node)));
        // A small one isn't pressed from farther than before.
        lens.names.grown = [(system + 1, LARGEST)].into();
        assert_eq!(lens.hit(at, &chart), None);
    }
}
