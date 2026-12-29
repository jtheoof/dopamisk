//! New Eden as its regions: a plate with a name for each, near where it is
//! on the game's map, and a line between those with a gate from one to the
//! other. Where the plates go is worked out here, off the UI's thread; no
//! gpui.

use super::chart::{Camera, Chart, Crosses};
use super::popup::{Area, XY};
use crate::eve_data::universe::Universe;
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

/// On the game's map, but nobody can go there. Pochven has no gate to
/// another region either, and is.
const OUT_OF_REACH: [&str; 3] = ["A821-A", "J7HZ-F", "UUA-F4"];

/// A region on it.
pub struct Region {
    pub id: u32,
    /// The middle of what its systems take on the chart, and how far that
    /// goes at least.
    pub middle: XY,
    pub extent: f32,
    /// Nodes of New Eden's chart.
    pub nodes: Vec<usize>,
}

pub struct Regions {
    pub all: Vec<Region>,
    /// Between two of `all`, once.
    pub lines: Vec<(usize, usize)>,
    /// The one of each node of the chart.
    pub of: Vec<Option<usize>>,
    bounds: Area,
}

/// What the plates have room in.
#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    pub area: Area,
    /// What they keep off in it.
    pub off: Vec<Area>,
    /// How big each is.
    pub plates: Vec<XY>,
    /// Between two of them.
    pub air: XY,
}

/// Where the plates went.
#[derive(Debug, Clone, PartialEq)]
pub struct Places {
    /// The middle of each.
    pub at: Vec<XY>,
    /// Whether it's over nothing: one that is isn't drawn.
    pub fits: Vec<bool>,
}

/// How the plates are in a window.
pub struct Settled {
    pub places: Places,
    /// How much smaller they are than they'd be with more room.
    pub by: f32,
    /// The strip at the left is theirs too.
    pub no_strip: bool,
}

/// A direction to go from one region to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

/// No region is drawn as smaller than this, in the chart's units.
const LEAST_EXTENT: f32 = 3000.0;
/// How often the plates are moved apart, and until when they're drawn to
/// where they belong and off the lines: then only off each other.
const STEPS: usize = 900;
const HOMING: usize = 600;
const OFF_LINES: usize = 700;
/// How many places are tried to each side for one that got stuck.
const STRAYS: i32 = 40;
/// Two regions this much of the game's map apart, to the side or up and
/// down, stay on their sides of each other.
const APART: f32 = 0.06;
/// And below the least they are elsewhere, where the strip is gone and
/// there's still no room.
const TIGHT: [f32; 2] = [0.9, 0.84];
/// One that's left out is as bad as neighbours this much on the wrong side
/// of each other, in pixels.
const LEFT_OUT: f32 = 40.0;
/// How much smaller plates may be, for all to fit.
const SMALLER: [f32; 3] = [1.0, 0.92, 0.84];

impl Regions {
    /// `chart` is New Eden's.
    pub fn new(data: &Universe, chart: &Chart) -> Self {
        let region = |node: usize| data.systems[chart.nodes[node].system].region;
        let crossing = chart.gates.iter().filter(|g| g.crosses == Crosses::Region);
        let pairs: Vec<(u32, u32)> = crossing.map(|g| (region(g.a), region(g.b))).collect();
        let known = chart.regions.iter().filter_map(|(id, _)| data.region(*id));
        let known = known.filter(|r| !OUT_OF_REACH.contains(&r.name.as_str()));
        let ids: BTreeSet<u32> = known.map(|r| r.id).collect();
        let index: HashMap<u32, usize> = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let of: Vec<Option<usize>> = (0..chart.nodes.len())
            .map(|node| index.get(&region(node)).copied())
            .collect();
        let mut nodes = vec![Vec::new(); ids.len()];
        for (node, of) in of.iter().enumerate() {
            if let Some(of) = *of {
                nodes[of].push(node);
            }
        }
        let all: Vec<Region> = (ids.into_iter().zip(nodes))
            .map(|(id, nodes)| {
                let ((x0, y0), (x1, y1)) = around(nodes.iter().map(|&n| chart.nodes[n].at));
                Region {
                    id,
                    middle: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
                    extent: (x1 - x0).max(y1 - y0).max(LEAST_EXTENT),
                    nodes,
                }
            })
            .collect();
        let line = |&(a, b): &(u32, u32)| (index[&a].min(index[&b]), index[&a].max(index[&b]));
        let lines: BTreeSet<(usize, usize)> = pairs.iter().map(line).collect();
        Regions {
            bounds: around(all.iter().map(|r| r.middle)),
            all,
            lines: lines.into_iter().collect(),
            of,
        }
    }

    pub fn find(&self, id: u32) -> Option<usize> {
        self.all.iter().position(|r| r.id == id)
    }

    pub fn has(&self, id: u32) -> bool {
        self.find(id).is_some()
    }

    /// Whether a gate leads from one to the other, or they're the same.
    pub fn are_near(&self, a: usize, b: usize) -> bool {
        a == b || self.lines.contains(&(a.min(b), a.max(b)))
    }

    /// Where the plates go in `room`, `strip` of it left free at its left:
    /// all of them, if they can, at first with smaller ones, down to
    /// `least`, then without the strip. What's in the strip has no say, or a
    /// map one knows by heart would change with it.
    pub fn settle(&self, room: &Room, strip: f32, least: f32) -> Settled {
        let smaller = SMALLER.into_iter().filter(|by| *by == 1.0 || *by >= least);
        let last = smaller.clone().next_back().unwrap_or(1.0);
        let ways = [false, true].into_iter();
        let ways = ways.flat_map(|no_strip| smaller.clone().map(move |by| (by, no_strip)));
        let tight = TIGHT.map(|by| (last * by, true));
        let mut best: Option<(f32, Settled)> = None;
        for (by, no_strip) in ways.chain(tight) {
            let mut room = room.clone();
            if !no_strip {
                room.area.0 .0 += strip;
            }
            for plate in &mut room.plates {
                *plate = ((plate.0 * by).ceil(), (plate.1 * by).ceil());
            }
            room.air = (room.air.0 * by, room.air.1 * by);
            let places = self.place(&room);
            let wrong = self.wrong(&places);
            if best.as_ref().is_none_or(|(least, _)| wrong < *least) {
                let settled = Settled {
                    places,
                    by,
                    no_strip,
                };
                best = Some((wrong, settled));
            }
            if wrong == 0.0 {
                break;
            }
        }
        best.expect("the first way is always tried").1
    }

    /// How far it is from all being there, on their sides of those they have
    /// a gate to.
    fn wrong(&self, places: &Places) -> f32 {
        let far = self
            .lines
            .iter()
            .map(|&(a, b)| self.astray(&places.at, a, b));
        // A pixel or two aren't seen.
        let far: f32 = far.filter(|far| *far > 2.0).sum();
        let left_out = places.fits.iter().filter(|fits| !**fits).count();
        far + left_out as f32 * LEFT_OUT
    }

    /// How far two are on the wrong side of each other.
    fn astray(&self, at: &[XY], a: usize, b: usize) -> f32 {
        let (x, y) = self.sides(a, b);
        let ((ax, ay), (bx, by)) = (at[a], at[b]);
        ((bx - ax) * x).max((by - ay) * y).max(0.0)
    }

    /// Which side of each other two regions are on the game's map: -1 or 1
    /// if the first is clearly left of the second or above it, or right of
    /// it or below, and 0 if it's neither.
    fn sides(&self, a: usize, b: usize) -> XY {
        let ((x0, y0), (x1, y1)) = self.bounds;
        let side = |a: f32, b: f32, all: f32| match (a - b) / all.max(1.0) {
            far if far.abs() < APART => 0.0,
            far => far.signum(),
        };
        let (a, b) = (self.all[a].middle, self.all[b].middle);
        (side(a.0, b.0, x1 - x0), side(a.1, b.1, y1 - y0))
    }

    /// Put those that got on the wrong side of each other back.
    fn keep_sides(&self, at: &mut [XY], sides: &[(usize, usize, XY)]) {
        for &(a, b, (x, y)) in sides {
            let over = (1.0 - (at[a].0 - at[b].0) * x).max(0.0) * x.abs() / 2.0;
            at[a].0 += over * x;
            at[b].0 -= over * x;
            let over = (1.0 - (at[a].1 - at[b].1) * y).max(0.0) * y.abs() / 2.0;
            at[a].1 += over * y;
            at[b].1 -= over * y;
        }
    }

    /// The middle of each plate, near where its region is on the game's
    /// map: off the others, and off the lines between others if it can be.
    fn place(&self, room: &Room) -> Places {
        let ((left, top), (right, bottom)) = room.area;
        let half = |i: usize| (room.plates[i].0 / 2.0, room.plates[i].1 / 2.0);
        let ((x0, y0), (x1, y1)) = self.bounds;
        let widest = room.plates.iter().fold(0.0, |w: f32, p| w.max(p.0)) / 2.0;
        let highest = room.plates.iter().fold(0.0, |h: f32, p| h.max(p.1)) / 2.0;
        let stretch = |v: f32, (from, to): XY, (a, b): XY| {
            a + (v - from) / (to - from).max(1.0) * (b - a).max(0.0)
        };
        let home = |r: &Region| {
            (
                stretch(r.middle.0, (x0, x1), (left + widest, right - widest)),
                stretch(r.middle.1, (y0, y1), (top + highest, bottom - highest)),
            )
        };
        let home: Vec<XY> = self.all.iter().map(home).collect();
        let mut at = home.clone();
        let all = 0..at.len();
        let sides = all.flat_map(|a| (a + 1..at.len()).map(move |b| (a, b)));
        let sides = sides.map(|(a, b)| (a, b, self.sides(a, b)));
        let sides: Vec<(usize, usize, XY)> = sides.filter(|s| s.2 != (0.0, 0.0)).collect();
        for step in 0..STEPS {
            if step < HOMING {
                for (at, home) in at.iter_mut().zip(&home) {
                    at.0 += (home.0 - at.0) * 0.03;
                    at.1 += (home.1 - at.1) * 0.03;
                }
            }
            if step < OFF_LINES {
                self.off_lines(&mut at, half);
            }
            self.keep_sides(&mut at, &sides);
            for a in 0..at.len() {
                for b in a + 1..at.len() {
                    let ((aw, ah), (bw, bh)) = (half(a), half(b));
                    let x = aw + bw + room.air.0 - (at[a].0 - at[b].0).abs();
                    let y = ah + bh + room.air.1 - (at[a].1 - at[b].1).abs();
                    if x <= 0.0 || y <= 0.0 {
                        continue;
                    }
                    // Half each, along what's shorter.
                    if x * 0.8 < y {
                        let by = if at[a].0 < at[b].0 { -x } else { x } / 2.0;
                        at[a].0 += by;
                        at[b].0 -= by;
                    } else {
                        let by = if at[a].1 < at[b].1 { -y } else { y } / 2.0;
                        at[a].1 += by;
                        at[b].1 -= by;
                    }
                }
            }
            for (i, at) in at.iter_mut().enumerate() {
                let (w, h) = half(i);
                for &off in &room.off {
                    *at = beside(*at, (w, h), off, room.area);
                }
                at.0 = at.0.min(right - w).max(left + w);
                at.1 = at.1.min(bottom - h).max(top + h);
            }
        }
        let fits = self.fits(&mut at, room);
        Places { at, fits }
    }

    /// Push plates off the lines between others, and those lines off them.
    fn off_lines(&self, at: &mut [XY], half: impl Fn(usize) -> XY) {
        for &(a, b) in &self.lines {
            let (from, to) = (at[a], at[b]);
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let long = dx.hypot(dy).max(1.0);
            // Across the line.
            let (nx, ny) = (-dy / long, dx / long);
            for i in (0..at.len()).filter(|&i| i != a && i != b) {
                let (x, y) = (at[i].0 - from.0, at[i].1 - from.1);
                let along = (x * dx + y * dy) / long / long;
                if !(0.03..=0.97).contains(&along) {
                    continue;
                }
                let far = x * nx + y * ny;
                let (w, h) = half(i);
                let over = nx.abs() * w + ny.abs() * h + 3.0 - far.abs();
                if over <= 0.0 {
                    continue;
                }
                let by = over.min(4.0) * if far < 0.0 { -0.16 } else { 0.16 };
                at[i].0 += nx * by;
                at[i].1 += ny * by;
                for (end, part) in [(a, 1.0 - along), (b, along)] {
                    at[end].0 -= nx * by * part * 0.6;
                    at[end].1 -= ny * by * part * 0.6;
                }
            }
        }
    }

    /// Which are over nothing, the biggest regions first. One that got stuck
    /// goes to the nearest free place, if there's one around.
    fn fits(&self, at: &mut [XY], room: &Room) -> Vec<bool> {
        let mut order: Vec<usize> = (0..at.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(self.all[i].nodes.len()));
        let mut taken = room.off.clone();
        let mut fits = vec![false; at.len()];
        // Moving them apart leaves some a hair too near.
        let free = |taken: &[Area], area: Area| !taken.iter().any(|&t| overlap_by(area, t, 0.5));
        for &i in &order {
            let area = plate(at[i], room.plates[i]);
            if free(&taken, area) {
                taken.push(area);
                fits[i] = true;
            }
        }
        let ((left, top), (right, bottom)) = room.area;
        for i in order {
            if fits[i] {
                continue;
            }
            let ((x, y), (w, h)) = (at[i], room.plates[i]);
            let steps = (-STRAYS..=STRAYS).flat_map(|a| (-STRAYS..=STRAYS).map(move |b| (a, b)));
            let step = (1.5 * w / STRAYS as f32, 3.0 * h / STRAYS as f32);
            let places = steps.map(|(a, b)| (x + a as f32 * step.0, y + b as f32 * step.1));
            let near = (0..at.len()).filter(|&b| b != i && self.are_near(i, b));
            let near: Vec<(XY, XY)> = near.map(|b| (at[b], self.sides(i, b))).collect();
            let sided = |(x, y): XY| {
                let on_side =
                    |&((bx, by), (sx, sy)): &(XY, XY)| (x - bx) * sx >= 0.0 && (y - by) * sy >= 0.0;
                near.iter().all(on_side)
            };
            let open = places.filter(|&place| sided(place)).filter(|&place| {
                let ((x0, y0), (x1, y1)) = plate(place, (w, h));
                x0 >= left
                    && y0 >= top
                    && x1 <= right
                    && y1 <= bottom
                    && free(&taken, plate(place, (w + room.air.0, h + room.air.1)))
            });
            let far = |(a, b): XY| (a - x).hypot(b - y);
            if let Some(place) = open.min_by(|a, b| far(*a).total_cmp(&far(*b))) {
                at[i] = place;
                taken.push(plate(place, (w, h)));
                fits[i] = true;
            }
        }
        fits
    }

    /// The next one from `from` that way: near, and not too far aside.
    pub fn next(&self, from: usize, way: Way, places: &Places) -> Option<usize> {
        let at = &places.at;
        let (x, y) = at[from];
        let far = |i: usize| {
            let (dx, dy) = (at[i].0 - x, at[i].1 - y);
            let (along, aside) = match way {
                Way::Left => (-dx, dy),
                Way::Right => (dx, dy),
                Way::Up => (-dy, dx),
                Way::Down => (dy, dx),
            };
            (along > 1.0 && aside.abs() <= along * 2.0).then_some((i, along + 2.0 * aside.abs()))
        };
        let near = (0..at.len()).filter(|&i| places.fits[i]).filter_map(far);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }
}

/// Where a plate around `at` is.
pub fn plate((x, y): XY, (w, h): XY) -> Area {
    ((x - w / 2.0, y - h / 2.0), (x + w / 2.0, y + h / 2.0))
}

fn overlap_by((a, b): Area, (c, d): Area, least: f32) -> bool {
    let wide = b.0.min(d.0) - a.0.max(c.0);
    let high = b.1.min(d.1) - a.1.max(c.1);
    wide > least && high > least
}

fn around(places: impl Iterator<Item = XY>) -> Area {
    let none = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    places.fold(none, |(a, b), (x, y)| {
        ((a.0.min(x), a.1.min(y)), (b.0.max(x), b.1.max(y)))
    })
}

/// The nearest place off `off` that's still in `area`.
fn beside((x, y): XY, (w, h): XY, off: Area, area: Area) -> XY {
    let ((left, top), (right, bottom)) =
        ((off.0 .0 - w, off.0 .1 - h), (off.1 .0 + w, off.1 .1 + h));
    if x <= left || x >= right || y <= top || y >= bottom {
        return (x, y);
    }
    let ((x0, y0), (x1, y1)) = area;
    let inside = |&(x, y): &XY| x >= x0 + w && x <= x1 - w && y >= y0 + h && y <= y1 - h;
    let far = |&(a, b): &XY| (a - x).abs() + (b - y).abs();
    let ways = [(left, y), (right, y), (x, top), (x, bottom)];
    let near = ways.into_iter().filter(inside);
    near.min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or((x, y))
}

/// From the regions into one of them, or back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flight {
    pub into: u32,
    pub back: bool,
}

const INTO_REGION: Duration = Duration::from_millis(550);
/// The names of what one gets to appear in this time.
const LANDING: Duration = Duration::from_millis(120);

impl Flight {
    /// `gone` after its start: how much of the way from the regions it is,
    /// and how much of the chart it ends at is there already. None once it's
    /// over.
    pub fn at(self, gone: Duration) -> Option<(f32, f32)> {
        let part = (gone.as_secs_f32() / INTO_REGION.as_secs_f32()).min(1.0);
        let landed = gone.saturating_sub(INTO_REGION).as_secs_f32() / LANDING.as_secs_f32();
        match self.back {
            true => (part < 1.0).then(|| (ease(1.0 - part), 0.0)),
            false => (landed < 1.0).then(|| (ease(part), landed)),
        }
    }

    /// How far the way back is already when it's turned around after `gone`.
    pub fn turned(self, gone: Duration) -> Duration {
        INTO_REGION.saturating_sub(gone)
    }
}

/// Slow, fast, slow.
fn ease(t: f32) -> f32 {
    match t < 0.5 {
        true => 4.0 * t.powi(3),
        false => 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0,
    }
}

pub fn between(a: f32, b: f32, part: f32) -> f32 {
    a + (b - a) * part
}

/// Zooming looks even when it goes by factors.
fn zoomed(a: f32, b: f32, part: f32) -> f32 {
    (a.ln() + (b.ln() - a.ln()) * part).exp()
}

/// Where a region is on the way: its middle on screen, and the pixels per
/// unit of the chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub at: XY,
    pub scale: f32,
}

/// How big a region's systems are together on its plate, in pixels.
const ON_PLATE: f32 = 9.0;

impl Regions {
    /// All of them, `part` of the way from their plates `into` one, to where
    /// `camera` has them in a window of that size: that one grows and pushes
    /// the others out. And how much of the plates is gone.
    pub fn on_the_way(
        &self,
        plates: &[XY],
        into: usize,
        part: f32,
        camera: Camera,
        (w, h): XY,
    ) -> (Vec<Placed>, f32) {
        let there = |i: usize| camera.to_screen(self.all[i].middle, w, h);
        let small = |i: usize| ON_PLATE / self.all[i].extent;
        let mix = |a: XY, b: XY, part| (between(a.0, b.0, part), between(a.1, b.1, part));
        let scale = zoomed(small(into), camera.scale, part);
        let grown = scale / small(into);
        let middle = mix(plates[into], there(into), part);
        let gone = (part * 1.7).min(1.0);
        let placed = (0..self.all.len()).map(|i| {
            let by_plate = (
                (plates[i].0 - plates[into].0) * grown,
                (plates[i].1 - plates[into].1) * grown,
            );
            let (from, to) = (self.all[into].middle, self.all[i].middle);
            let by_map = ((to.0 - from.0) * scale, (to.1 - from.1) * scale);
            let (x, y) = mix(by_plate, by_map, gone);
            Placed {
                at: (middle.0 + x, middle.1 + y),
                scale: zoomed(small(i) * grown, scale, gone),
            }
        });
        (placed.collect(), gone)
    }
}

/// The colours of a region's systems as parts of one, in the order of the
/// legend; then the rest, which have nothing to say.
pub fn shares(
    systems: impl Iterator<Item = Option<u32>>,
    legend: &[(u32, String)],
) -> Vec<(Option<u32>, f32)> {
    let mut count: Vec<(Option<u32>, usize)> = Vec::new();
    let mut all = 0;
    for ink in systems {
        all += 1;
        match count.iter_mut().find(|(there, _)| *there == ink) {
            Some((_, n)) => *n += 1,
            None => count.push((ink, 1)),
        }
    }
    let place = |ink: Option<u32>| match ink {
        Some(ink) => (legend.iter().position(|(c, _)| *c == ink)).unwrap_or(legend.len()),
        None => usize::MAX,
    };
    count.sort_by_key(|&(ink, _)| (place(ink), ink));
    let part = |(ink, n)| (ink, n as f32 / all as f32);
    count.into_iter().map(part).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::chart::Kind;

    fn new_eden() -> (Chart, Regions) {
        let data = crate::eve_data::universe();
        let chart = Chart::new(data, Kind::NewEden);
        let regions = Regions::new(data, &chart);
        (chart, regions)
    }

    fn id(name: &str) -> u32 {
        let data = crate::eve_data::universe();
        data.regions.iter().find(|r| r.name == name).unwrap().id
    }

    /// Plates about as wide as their names.
    fn room(regions: &Regions, (w, h): XY, scale: f32) -> Room {
        let data = crate::eve_data::universe();
        let plate = |r: &Region| {
            let letters = data.region(r.id).unwrap().name.len() as f32;
            (
                (letters * 7.3).max(84.0) * scale + 14.0 * scale,
                48.5 * scale,
            )
        };
        Room {
            area: ((8.0, 8.0), (w - 8.0, h - 8.0)),
            off: Vec::new(),
            plates: regions.all.iter().map(plate).collect(),
            air: (6.0 * scale, 5.0 * scale),
        }
    }

    #[test]
    fn those_nobody_can_go_to_are_left_out() {
        let (_, regions) = new_eden();
        assert_eq!(regions.all.len(), 67);
        for name in ["A821-A", "J7HZ-F", "UUA-F4"] {
            assert!(regions.find(id(name)).is_none(), "{name}");
        }
        let of = |name| regions.find(id(name)).unwrap();
        let pochven = of("Pochven");
        assert!(!regions
            .lines
            .iter()
            .any(|&(a, b)| a == pochven || b == pochven));
        assert!(regions.are_near(of("Catch"), of("Providence")));
        assert!(regions.are_near(of("Providence"), of("Catch")));
        assert!(!regions.are_near(of("Catch"), of("The Forge")));
    }

    #[test]
    fn plates_have_room_and_are_over_nothing() {
        let (_, regions) = new_eden();
        for ((w, h), scale) in [
            ((1280.0, 760.0), 1.0),
            ((560.0, 590.0), 0.75),
            ((3840.0, 2000.0), 2.0),
        ] {
            let mut room = room(&regions, (w, h), scale);
            let off = |wide: f32| ((w - wide, h - 48.0), (w - 8.0, h - 8.0));
            room.off = vec![off(80.0), ((w - 48.0, 8.0), (w - 8.0, 48.0))];
            let Settled {
                places: there, by, ..
            } = regions.settle(&room, 0.0, 1.0);
            assert!(there.fits.iter().all(|fits| *fits), "{w} x {h}");
            let areas: Vec<Area> = (there.at.iter().zip(&room.plates))
                .map(|(at, size)| plate(*at, ((size.0 * by).ceil(), (size.1 * by).ceil())))
                .collect();
            for (i, a) in areas.iter().enumerate() {
                assert!(a.0 .0 > 7.0 && a.1 .0 < w - 7.0 && a.0 .1 > 7.0 && a.1 .1 < h - 7.0);
                assert!(room.off.iter().all(|off| !overlap_by(*a, *off, 0.5)));
                assert!(areas[i + 1..].iter().all(|b| !overlap_by(*a, *b, 0.5)));
            }
        }
    }

    /// Khanid isn't below Querious, whatever the window: those with a gate
    /// between them are where EVE's map has them.
    #[test]
    fn neighbours_stay_on_their_sides() {
        let (_, regions) = new_eden();
        for (size, scale, strip) in [
            ((1200.0, 630.0), 1.0, true),
            ((1900.0, 930.0), 1.33, true),
            ((1000.0, 900.0), 1.05, true),
            ((700.0, 600.0), 0.8, false),
            ((560.0, 590.0), 0.75, false),
            ((500.0, 700.0), 0.75, false),
        ] {
            let there = regions.settle(&room(&regions, size, scale), 200.0, 0.75 / scale);
            assert_eq!(there.no_strip, !strip, "{size:?}");
            assert!(there.places.fits.iter().all(|fits| *fits), "{size:?}");
            let at = &there.places.at;
            if strip {
                let left = |i: usize| at[i].0 - regions_half(&regions, i, scale * there.by);
                assert!((0..at.len()).all(|i| left(i) > 206.0), "{size:?}");
            }
            for &(a, b) in &regions.lines {
                let far = regions.astray(at, a, b);
                assert!(
                    far <= 2.0,
                    "{size:?}: {} and {}, {far}",
                    regions.all[a].id,
                    regions.all[b].id
                );
            }
        }
    }

    fn regions_half(regions: &Regions, i: usize, scale: f32) -> f32 {
        room(regions, (0.0, 0.0), scale).plates[i].0 / 2.0
    }

    #[test]
    fn a_tiny_window_leaves_some_out_and_overlaps_none() {
        let (_, regions) = new_eden();
        let room = room(&regions, (300.0, 200.0), 0.8);
        let there = regions.place(&room);
        let areas: Vec<Area> = (there.at.iter().zip(&room.plates).zip(&there.fits))
            .filter(|(_, fits)| **fits)
            .map(|((at, size), _)| plate(*at, *size))
            .collect();
        assert!(!areas.is_empty() && areas.len() < 67);
        for (i, a) in areas.iter().enumerate() {
            assert!(areas[i + 1..].iter().all(|b| !overlap_by(*a, *b, 0.5)));
        }
    }

    #[test]
    fn arrows_reach_every_region() {
        let (_, regions) = new_eden();
        let at = regions.place(&room(&regions, (1280.0, 760.0), 1.0));
        let mut seen = vec![false; at.at.len()];
        let mut next = vec![0];
        while let Some(i) = next.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let ways = [Way::Left, Way::Right, Way::Up, Way::Down];
            next.extend(ways.iter().filter_map(|&way| regions.next(i, way, &at)));
        }
        assert!(seen.iter().all(|seen| *seen));
    }

    #[test]
    fn a_flight_starts_at_the_plates_and_ends_at_the_chart() {
        let (_, regions) = new_eden();
        let size = (1280.0, 760.0);
        let plates = regions.place(&room(&regions, size, 1.0)).at;
        let near = |a: XY, b: XY| (a.0 - b.0).hypot(a.1 - b.1) < 0.5;
        let data = crate::eve_data::universe();
        let catch = Chart::new(data, Kind::Region(id("Catch")));
        let into = regions.find(id("Catch")).unwrap();
        let camera = Camera::fit(&catch, size.0, size.1);
        let (start, gone) = regions.on_the_way(&plates, into, 0.0, camera, size);
        assert!(gone == 0.0 && start.iter().zip(&plates).all(|(p, at)| near(p.at, *at)));
        let (end, gone) = regions.on_the_way(&plates, into, 1.0, camera, size);
        assert_eq!(gone, 1.0);
        let there = camera.to_screen(regions.all[into].middle, size.0, size.1);
        assert!(near(end[into].at, there));
        assert!((end[into].scale / camera.scale - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_flight_turned_around_goes_on_from_where_it_was() {
        let flight = Flight {
            into: 7,
            back: false,
        };
        let back = Flight {
            back: true,
            ..flight
        };
        let gone = Duration::from_millis(100);
        let (there, _) = flight.at(gone).unwrap();
        let (again, _) = back.at(flight.turned(gone)).unwrap();
        assert!((there - again).abs() < 1e-3);
        assert_eq!(flight.at(Duration::ZERO), Some((0.0, 0.0)));
        // Landed: all of the way, and the names come.
        let (part, names) = flight.at(Duration::from_millis(610)).unwrap();
        assert!(part == 1.0 && (names - 0.5).abs() < 0.01);
        assert_eq!(flight.at(Duration::from_secs(1)), None);
        assert_eq!(back.at(Duration::from_millis(550)), None);
    }

    #[test]
    fn colours_are_in_the_order_of_the_legend() {
        let legend = vec![(7, "a".to_string()), (3, "b".to_string())];
        let systems = [None, Some(3), Some(7), Some(3)];
        assert_eq!(
            shares(systems.into_iter(), &legend),
            [(Some(7), 0.25), (Some(3), 0.5), (None, 0.25)]
        );
        assert!(shares([].into_iter(), &legend).is_empty());
    }
}
