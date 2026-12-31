//! The systems around one as a row per jump: that one at the top, those a
//! jump away in the row under it, and so on. All of it fits the window, so
//! places are pixels from the map's corner, not units of a layout: those
//! before the map is zoomed.
//!
//! A row that's too wide is cut at its right end, but never a system that's
//! asked for, nor what's on the way there, as long as those have room.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::chart::{Chart, Kind, Node};
use super::popup::XY;
use crate::eve_data::universe::Universe;

/// The most rows under the first: with more, few names have room.
pub const MOST_ROWS: u32 = 5;

/// How Nearby shows the systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Where the game's map has them.
    Game,
    Rows,
}

impl View {
    pub fn key(self) -> &'static str {
        match self {
            View::Game => "game",
            View::Rows => "rows",
        }
    }

    pub fn from_key(key: &str) -> Option<View> {
        [View::Game, View::Rows]
            .into_iter()
            .find(|v| v.key() == key)
    }
}

/// Between two systems of a row: the least that has room for names, with
/// every other one lower, and the most.
const LEAST: f32 = 52.0;
const MOST: f32 = 126.0;
/// Closer than this, every other one is so much lower.
const TIGHT: f32 = 84.0;
const LOWER: f32 = 26.0;
/// But no more than this share of a row: it would look like the next one.
const LOWER_AT_MOST: f32 = 0.5;
/// Closer than this, names go under their systems, or with less than this
/// beside the widest row: the last one's has no room beside it.
const NARROW: f32 = 110.0;
const NAMED: f32 = 130.0;
/// Between two rows at most, and what's left free over and under them.
const HIGH: f32 = 118.0;
const TOP: f32 = 56.0;
const BOTTOM: f32 = 50.0;
/// At both sides: the numbers, and half a name.
const SIDE: f32 = 74.0;
/// How far a gate along a row goes over the systems between its ends.
const BEND: f32 = 42.0;

/// What the rows may take of the map.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Space {
    pub size: XY,
    /// Between what's at its sides.
    pub left: f32,
    pub right: f32,
}

impl Space {
    /// How many systems a row has room for.
    fn holds(&self) -> usize {
        let room = (self.right - self.left - 2.0 * SIDE).max(0.0);
        ((room / LEAST) as usize + 1).max(2)
    }

    /// The same with `strip` left free at the left, if that leaves enough.
    pub fn beside(self, strip: f32) -> Option<Space> {
        let left = self.left.max(strip);
        let space = Space { left, ..self };
        (space.holds() >= 10).then_some(space)
    }
}

/// What to lay out.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub centre: usize,
    pub jumps: u32,
    pub space: Space,
    /// Never left out, in order.
    pub keep: Vec<usize>,
    /// With the gates between two systems of the same row.
    pub row_gates: bool,
}

/// What a row leaves out.
#[derive(Debug, Clone, PartialEq)]
pub struct Rest {
    pub systems: Vec<usize>,
    /// The middle of what says so.
    pub at: XY,
}

pub struct Rows {
    pub asked: Asked,
    distance: HashMap<usize, u32>,
    /// All systems of each row from the left, also those left out.
    order: Vec<Vec<usize>>,
    nodes: Vec<Node>,
    pub rest: Vec<Rest>,
    /// Between two systems of a row, and between two rows.
    pub pitch: f32,
    pub high: f32,
    /// How much lower every other system of a row is, if it is.
    lower: f32,
}

impl Rows {
    /// `last` is what was shown before: around the same system, those that
    /// are in it stay in their order; around another one, they keep their
    /// left and right as far as their gates allow.
    pub fn new(data: &Universe, asked: Asked, last: Option<&Rows>) -> Rows {
        let Asked { centre, jumps, .. } = asked;
        let mut distance = data.jumps([centre], jumps);
        distance.retain(|&s, _| s == centre || data.systems[s].map.is_some());
        let order = order(data, centre, jumps, &distance, last);
        let mut rows = Rows {
            asked,
            distance,
            order,
            nodes: Vec::new(),
            rest: Vec::new(),
            pitch: MOST,
            high: HIGH,
            lower: 0.0,
        };
        rows.place(data);
        rows
    }

    /// Leave out what has no room, and say where the others go.
    fn place(&mut self, data: &Universe) {
        let space = self.asked.space;
        let holds = space.holds();
        let mut kept: HashSet<usize> = HashSet::new();
        for &system in &self.asked.keep {
            if self.distance.contains_key(&system) {
                kept.insert(system);
                kept.extend(self.way(data, system).iter().map(|(from, _)| *from));
            }
        }
        let mut shown: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
        let mut gone: HashSet<usize> = HashSet::new();
        for (n, row) in self.order.iter().enumerate() {
            // Nor those that nothing shown leads to.
            let leads = |s: &usize| n == 0 || self.before(data, *s).any(|b| !gone.contains(&b));
            let (mut there, mut rest): (Vec<usize>, Vec<usize>) =
                row.iter().partition(|s| leads(s));
            if there.len() + usize::from(!rest.is_empty()) > holds {
                for also_kept in [false, true] {
                    for i in (0..there.len()).rev() {
                        if there.len() < holds {
                            break;
                        }
                        if also_kept || !kept.contains(&there[i]) {
                            rest.push(there.remove(i));
                        }
                    }
                }
            }
            gone.extend(&rest);
            shown.push((there, rest));
        }
        let places =
            |(there, rest): &(Vec<usize>, Vec<usize>)| there.len() + usize::from(!rest.is_empty());
        let widest = shown.iter().map(places).max().unwrap_or(1);
        let (w, h) = (space.right - space.left, space.size.1);
        let between = widest.saturating_sub(1).max(1) as f32;
        self.pitch = ((w - 2.0 * SIDE) / between).clamp(LEAST, MOST);
        let lower = if self.is_tight() { LOWER } else { 0.0 };
        let rows = self.asked.jumps.max(1) as f32;
        self.high = ((h - TOP - BOTTOM - lower) / rows).clamp(1.0, HIGH);
        self.lower = lower.min(self.high * LOWER_AT_MOST);
        let middle = (space.left + space.right) / 2.0;
        for (n, row) in shown.into_iter().enumerate() {
            let first = middle - places(&row).saturating_sub(1) as f32 / 2.0 * self.pitch;
            let (pitch, lower, y) = (self.pitch, self.lower, self.y(n));
            let at = |i: usize| (first + i as f32 * pitch, y);
            let (there, systems) = row;
            for (i, &system) in there.iter().enumerate() {
                let (x, y) = at(i);
                let y = y + if i % 2 == 1 { lower } else { 0.0 };
                self.nodes.push(Node { system, at: (x, y) });
            }
            if !systems.is_empty() {
                let at = at(there.len());
                self.rest.push(Rest { systems, at });
            }
        }
    }

    fn y(&self, row: usize) -> f32 {
        TOP + row as f32 * self.high
    }

    fn is_tight(&self) -> bool {
        self.pitch < TIGHT
    }

    /// Whether names go under their systems, not beside them, at a zoom.
    pub fn is_narrow(&self, scale: f32) -> bool {
        let Space { left, right, .. } = self.asked.space;
        let ends = self
            .nodes
            .iter()
            .map(|n| n.at.0)
            .chain(self.rest.iter().map(|r| r.at.0));
        self.pitch * scale < NARROW || (right - ends.fold(left, f32::max)) * scale < NAMED
    }

    /// The middle of each row, for its number.
    pub fn middles(&self) -> impl Iterator<Item = f32> + '_ {
        (0..self.order.len()).map(move |n| self.y(n) + self.lower / 2.0)
    }

    /// Where a place in `last` is now that the window has other room: as far
    /// from the middle and as far down, counted in systems and rows.
    pub fn moved(&self, last: &Rows, (x, y): XY) -> XY {
        let middle = |rows: &Rows| (rows.asked.space.left + rows.asked.space.right) / 2.0;
        (
            middle(self) + (x - middle(last)) / last.pitch * self.pitch,
            TOP + (y - TOP) / last.high * self.high,
        )
    }

    /// Where a system is once nothing slides.
    pub fn place_of(&self, system: usize) -> Option<XY> {
        let node = self.nodes.iter().find(|n| n.system == system)?;
        Some(node.at)
    }

    /// Whether a system is in one of the rows, or left out of it.
    pub fn has(&self, system: usize) -> bool {
        self.distance.contains_key(&system)
    }

    /// Those a gate nearer that lead to a system.
    fn before<'a>(&'a self, data: &'a Universe, system: usize) -> impl Iterator<Item = usize> + 'a {
        let far = self.distance.get(&system).copied().unwrap_or(0);
        let next = data.next_to(system).iter().copied();
        next.filter(move |s| self.distance.get(s).is_some_and(|d| d + 1 == far))
    }

    /// The gates of all the shortest ways to a system, each from its nearer
    /// end.
    pub fn way(&self, data: &Universe, to: usize) -> Vec<(usize, usize)> {
        let (mut gates, mut done) = (Vec::new(), HashSet::from([to]));
        let mut next = vec![to];
        while let Some(system) = next.pop() {
            for before in self.before(data, system) {
                gates.push((before, system));
                if done.insert(before) {
                    next.push(before);
                }
            }
        }
        gates
    }

    /// How far a gate between two systems of a row bends over those between
    /// them, for ends at `a` and `b`: not at all if they're neighbours, and
    /// less while one is on its way from another row.
    pub fn bend(&self, (a, b): (usize, usize), (p, q): (XY, XY)) -> f32 {
        if !self.is_level(a, b) || (p.0 - q.0).abs() < self.pitch * 1.5 {
            return 0.0;
        }
        let off = ((p.1 - q.1).abs() - LOWER).max(0.0);
        BEND * (1.0 - off / self.high.max(1.0)).max(0.0)
    }

    pub fn chart(&self, data: &Universe) -> Chart {
        self.with(data, self.nodes.clone())
    }

    fn with(&self, data: &Universe, nodes: Vec<Node>) -> Chart {
        let Asked { centre, jumps, .. } = self.asked;
        let (w, h) = self.asked.space.size;
        let mut chart = Chart::build(data, Kind::Rows { centre, jumps }, nodes, self.pitch);
        chart.bounds = (0.0, 0.0, w, h);
        if !self.asked.row_gates {
            let system = |node: usize| chart.nodes[node].system;
            (chart.gates).retain(|g| !self.is_level(system(g.a), system(g.b)));
        }
        chart
    }

    /// Whether two systems are in the same row.
    fn is_level(&self, a: usize, b: usize) -> bool {
        let far = |system| self.distance.get(&system);
        far(a).is_some() && far(a) == far(b)
    }
}

/// The systems of each row from the left: by where those that lead to them
/// are, then by where all that's behind them was before, then by name.
fn order(
    data: &Universe,
    centre: usize,
    jumps: u32,
    distance: &HashMap<usize, u32>,
    last: Option<&Rows>,
) -> Vec<Vec<usize>> {
    let same = last.filter(|last| last.asked.centre == centre);
    let middle = |row: &[usize]| row.len().saturating_sub(1) as f32 / 2.0;
    let mut was: HashMap<usize, f32> = HashMap::new();
    for row in last.iter().flat_map(|last| &last.order) {
        was.extend((row.iter().enumerate()).map(|(i, &s)| (s, i as f32 - middle(row))));
    }
    let mut x: HashMap<usize, f32> = HashMap::new();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for n in 0..=jumps {
        let row = match same.and_then(|last| last.order.get(n as usize)) {
            Some(row) => row.clone(),
            None => {
                let there = distance.iter().filter(|(_, d)| **d == n);
                let key = |system: usize| {
                    let from = data.next_to(system).iter();
                    let from = from.filter(|s| distance.get(s).is_some_and(|d| d + 1 == n));
                    let from = mean(from.filter_map(|s| x.get(s)));
                    // Thirds don't add up to the same in any order.
                    let from = (from * 1000.0).round() as i64;
                    let behind = behind(data, system, distance);
                    (from, mean(behind.iter().filter_map(|s| was.get(s))))
                };
                let mut row: Vec<_> = there.map(|(&s, _)| (key(s), s)).collect();
                row.sort_by(|(a, s), (b, o)| {
                    let by_name = || data.systems[*s].name.cmp(&data.systems[*o].name);
                    let by_place = a.0.cmp(&b.0).then(a.1.total_cmp(&b.1));
                    by_place.then_with(by_name)
                });
                row.into_iter().map(|(_, s)| s).collect()
            }
        };
        x.extend((row.iter().enumerate()).map(|(i, &s)| (s, i as f32 - middle(&row))));
        rows.push(row);
    }
    rows
}

fn mean<'a>(all: impl Iterator<Item = &'a f32>) -> f32 {
    let (sum, n) = all.fold((0.0, 0), |(sum, n), x| (sum + x, n + 1));
    sum / n.max(1) as f32
}

/// A system and those its gates lead on to, away from the first row, in the
/// order they're met.
fn behind(data: &Universe, system: usize, distance: &HashMap<usize, u32>) -> Vec<usize> {
    let mut all = vec![system];
    let mut met = HashSet::from([system]);
    let mut i = 0;
    while let Some(&at) = all.get(i) {
        let next = data.next_to(at).iter().copied();
        let on = next.filter(|s| distance.get(s).is_some_and(|d| *d == distance[&at] + 1));
        all.extend(on.filter(|s| met.insert(*s)));
        i += 1;
    }
    all
}

/// How long systems take to their new places.
const SLIDES: Duration = Duration::from_millis(300);

/// How much there is to see of the systems that come or go; all of the rest.
pub type Seen = HashMap<usize, f32>;

/// The way from where systems were to their places in new rows.
pub struct Slide {
    from: Vec<(Node, f32)>,
    start: Instant,
}

impl Slide {
    /// From `chart` as it's drawn now, maybe on its way itself. None if
    /// there's nothing in the new rows to see move.
    pub fn new(chart: &Chart, seen: &Seen, to: &Rows, start: Instant) -> Option<Slide> {
        let moves = |n: &Node| chart.node(n.system).map(|i| chart.nodes[i].at != n.at);
        let moves: Vec<Option<bool>> = to.nodes.iter().map(moves).collect();
        let stays = moves.iter().any(|m| m.is_some());
        let same = chart.nodes.len() == moves.len() && moves.iter().all(|m| *m == Some(false));
        if !stays || same {
            return None;
        }
        let seen = |n: &Node| (*n, seen.get(&n.system).copied().unwrap_or(1.0));
        let from = chart.nodes.iter().map(seen).collect();
        Some(Slide { from, start })
    }

    pub fn is_over(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= SLIDES
    }

    /// The chart on its way to `to`, at `now`.
    pub fn at(&self, data: &Universe, to: &Rows, now: Instant) -> (Chart, Seen) {
        let gone = now.saturating_duration_since(self.start);
        let done = (gone.as_secs_f32() / SLIDES.as_secs_f32()).min(1.0);
        // Fast, then slowing down as they get there.
        let done = 1.0 - (1.0 - done).powi(3);
        let between = |a: f32, b: f32| a + (b - a) * done;
        let mut from: HashMap<usize, (XY, f32)> = HashMap::new();
        from.extend(self.from.iter().map(|(n, seen)| (n.system, (n.at, *seen))));
        let mut seen = Seen::new();
        let mut nodes = Vec::with_capacity(self.from.len());
        for node in &to.nodes {
            let (at, was) = from.remove(&node.system).unwrap_or((node.at, 0.0));
            if was < 1.0 {
                seen.insert(node.system, between(was, 1.0));
            }
            let at = (between(at.0, node.at.0), between(at.1, node.at.1));
            nodes.push(Node { at, ..*node });
        }
        for (node, was) in self
            .from
            .iter()
            .filter(|(n, _)| from.contains_key(&n.system))
        {
            seen.insert(node.system, between(*was, 0.0));
            nodes.push(*node);
        }
        (to.with(data, nodes), seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::chart::Camera;

    const WIDE: XY = (1280.0, 660.0);

    fn data() -> &'static Universe {
        crate::eve_data::universe()
    }

    fn id(name: &str) -> usize {
        data().find(name).unwrap()
    }

    fn asked(centre: &str, jumps: u32, size: XY, keep: &[&str]) -> Asked {
        Asked {
            centre: id(centre),
            jumps,
            space: Space {
                size,
                left: 0.0,
                right: size.0,
            },
            keep: keep.iter().map(|s| id(s)).collect(),
            row_gates: true,
        }
    }

    fn rows(centre: &str, jumps: u32, size: XY, keep: &[&str]) -> Rows {
        Rows::new(data(), asked(centre, jumps, size, keep), None)
    }

    fn place(chart: &Chart, system: usize) -> XY {
        chart.nodes[chart.node(system).unwrap()].at
    }

    #[test]
    fn a_system_without_gates_is_alone() {
        // Nobody can get to WF-1LM by gate.
        let rows = rows("WF-1LM", 5, WIDE, &[]);
        let chart = rows.chart(data());
        assert_eq!(chart.nodes.len(), 1);
        assert!(rows.rest.is_empty() && chart.gates.is_empty());
        let (x, y) = chart.nodes[0].at;
        assert!((x - WIDE.0 / 2.0).abs() < 0.1 && y == TOP);
    }

    #[test]
    fn in_a_low_window_each_system_is_in_its_own_row() {
        for height in [660.0, 300.0, 200.0, 140.0] {
            let rows = rows("V-3YG7", 5, (640.0, height), &[]);
            assert!(rows.is_tight());
            let far = data().jumps([id("V-3YG7")], 5);
            let middles: Vec<f32> = rows.middles().collect();
            for node in &rows.nodes {
                let row = middles[far[&node.system] as usize];
                assert!((node.at.1 - row).abs() < rows.high / 2.0, "{height}");
            }
        }
    }

    #[test]
    fn a_row_per_jump_with_all_in_the_window() {
        for (centre, jumps, size) in [
            ("HED-GP", 3, WIDE),
            ("V-3YG7", 5, (640.0, 520.0)),
            ("GE-8JV", 1, (300.0, 200.0)),
        ] {
            let rows = rows(centre, jumps, size, &[]);
            let far = data().jumps([id(centre)], jumps);
            let chart = rows.chart(data());
            let left_out: usize = rows.rest.iter().map(|r| r.systems.len()).sum();
            assert_eq!(chart.nodes.len() + left_out, far.len());
            let mut places = Vec::new();
            for node in &chart.nodes {
                let (x, y) = node.at;
                assert!(x > 0.0 && x < size.0 && y > 0.0 && y < size.1, "{x} {y}");
                let row = rows.y(far[&node.system] as usize);
                assert!(y == row || y == row + LOWER);
                places.push((x as i32, y as i32));
            }
            places.extend(rows.rest.iter().map(|r| (r.at.0 as i32, r.at.1 as i32)));
            let all = places.len();
            places.sort_unstable();
            places.dedup();
            assert_eq!(places.len(), all, "none over another");
        }
    }

    #[test]
    fn they_fit_at_the_furthest_and_never_leave_the_window() {
        let rows = rows("V-3YG7", 5, WIDE, &[]);
        let (chart, (w, h)) = (rows.chart(data()), WIDE);
        let fit = Camera::fit(&chart, w, h);
        assert_eq!(fit.pan(300.0, -200.0, &chart), fit, "nowhere to go");
        assert_eq!(fit.zoom_at(0.5, (90.0, 40.0), WIDE, 1.0, &chart), fit);
        let at = (900.0, 500.0);
        let close = fit.zoom_at(2.0, at, WIDE, 1.0, &chart);
        assert_eq!(close.scale, 2.0);
        let there = close.to_screen(fit.to_chart(at, w, h), w, h);
        assert!((there.0 - at.0).abs() < 0.01 && (there.1 - at.1).abs() < 0.01);
        for (dx, dy) in [(9e4, 9e4), (-9e4, -9e4)] {
            let end = close.pan(dx, dy, &chart);
            let (from, to) = (end.to_chart((0.0, 0.0), w, h), end.to_chart(WIDE, w, h));
            assert!(from.0 > -0.01 && from.1 > -0.01, "{from:?}");
            assert!(to.0 < w + 0.01 && to.1 < h + 0.01, "{to:?}");
        }
        let far_corner = close.pan(-9e4, -9e4, &chart);
        assert_eq!(far_corner.zoom_at(0.1, (0.0, 0.0), WIDE, 1.0, &chart), fit);
    }

    #[test]
    fn names_go_beside_their_systems_once_there_is_room() {
        let rows = rows("V-3YG7", 5, (900.0, 660.0), &[]);
        assert!(rows.is_narrow(1.0));
        assert!(!rows.is_narrow(3.0));
    }

    #[test]
    fn what_was_in_the_middle_stays_there_in_another_window() {
        let wide = rows("V-3YG7", 3, WIDE, &[]);
        let mut asked = wide.asked.clone();
        asked.space.right -= 200.0;
        asked.space.size.1 -= 150.0;
        let small = Rows::new(data(), asked, Some(&wide));
        assert!(small.rest.is_empty() && wide.rest.is_empty());
        let (from, to) = (wide.chart(data()), small.chart(data()));
        for node in &from.nodes {
            let ((x, y), there) = (small.moved(&wide, node.at), place(&to, node.system));
            // But for those that are lower where it's tight.
            assert!((x - there.0).abs() < 0.1 && (y - there.1).abs() <= LOWER + 0.1);
        }
        let (x, y) = wide.moved(&small, small.moved(&wide, (400.0, 300.0)));
        assert!((x - 400.0).abs() < 0.01 && (y - 300.0).abs() < 0.01);
    }

    #[test]
    fn a_window_that_is_too_small_is_no_problem() {
        for size in [(0.0, 0.0), (40.0, 900.0), (900.0, 10.0)] {
            let rows = rows("V-3YG7", 5, size, &["I-8D0G", "HED-GP"]);
            assert!(rows.chart(data()).nodes.iter().all(|n| n.at.0.is_finite()));
        }
    }

    #[test]
    fn the_right_end_is_left_out_but_not_what_is_asked_for() {
        let narrow = (640.0, 560.0);
        let quiet = rows("V-3YG7", 5, narrow, &[]);
        assert!(!quiet.rest.is_empty());
        for rest in &quiet.rest {
            for &system in &rest.systems {
                let name = data().systems[system].name.as_str();
                let rows = rows("V-3YG7", 5, narrow, &[name]);
                let chart = rows.chart(data());
                assert!(chart.node(system).is_some(), "{name} is asked for");
                for (from, to) in rows.way(data(), system) {
                    assert!(chart.node(from).is_some() && chart.node(to).is_some());
                }
            }
        }
        // What's behind one that's left out is too.
        let chart = quiet.chart(data());
        for node in chart.nodes.iter().filter(|n| n.system != id("V-3YG7")) {
            let mut before = quiet.before(data(), node.system);
            assert!(before.any(|b| chart.node(b).is_some()));
        }
    }

    #[test]
    fn more_asked_for_than_has_room_is_left_out_too() {
        let all = data().jumps([id("V-3YG7")], 5);
        let mut asked = asked("V-3YG7", 5, (400.0, 560.0), &[]);
        asked.keep = all.keys().copied().collect();
        let rows = Rows::new(data(), asked, None);
        let chart = rows.chart(data());
        assert!(chart.nodes.iter().all(|n| n.at.0 < 400.0));
        assert!(rows.rest.iter().all(|r| r.at.0 < 400.0));
    }

    #[test]
    fn two_ways_of_the_same_length_are_both_on_the_way() {
        let rows = rows("GE-8JV", 3, WIDE, &[]);
        let mut way = rows.way(data(), id("3GD6-8"));
        way.sort_unstable();
        let gate = |a, b| (id(a), id(b));
        let mut want = vec![
            gate("GE-8JV", "3-OKDA"),
            gate("GE-8JV", "YHN-3K"),
            gate("3-OKDA", "3GD6-8"),
            gate("YHN-3K", "3GD6-8"),
        ];
        want.sort_unstable();
        assert_eq!(way, want);
        assert!(rows.way(data(), id("GE-8JV")).is_empty());
        assert!(rows.way(data(), id("Jita")).is_empty(), "not near");
    }

    #[test]
    fn the_same_every_time_and_with_other_intel() {
        let first = rows("V-3YG7", 4, WIDE, &[]);
        let again = rows("V-3YG7", 4, WIDE, &[]);
        assert_eq!(first.order, again.order);
        let news = Rows::new(
            data(),
            asked("V-3YG7", 5, (640.0, 560.0), &["I-8D0G"]),
            Some(&first),
        );
        assert_eq!(news.order[..5], first.order[..]);
    }

    #[test]
    fn those_of_a_gate_keep_their_left_and_right_after_a_jump() {
        let mut before = rows("HED-GP", 3, WIDE, &[]);
        // Not by name.
        before.order.iter_mut().for_each(|row| row.reverse());
        let was = |s: usize| {
            let row = before.order.iter().find(|row| row.contains(&s))?;
            let i = row.iter().position(|o| *o == s)?;
            Some(i as f32 - (row.len() - 1) as f32 / 2.0)
        };
        let after = Rows::new(data(), asked("SV5-8N", 3, WIDE, &[]), Some(&before));
        assert_eq!(after.order[0], [id("SV5-8N")]);
        // Behind Keberz, as before: three of the same gate.
        let of_keberz = |s: &usize| data().next_to(id("Keberz")).contains(s) && *s != id("HED-GP");
        let there: Vec<usize> = after.order[3].iter().copied().filter(of_keberz).collect();
        assert!(there.len() > 1);
        assert!(there.windows(2).all(|two| was(two[0]) < was(two[1])));
    }

    #[test]
    fn a_gate_along_a_row_bends_over_those_between() {
        let rows = rows("GE-8JV", 3, WIDE, &[]);
        let pair = (id("3-OKDA"), id("YHN-3K"));
        assert_eq!(rows.bend(pair, ((0.0, 9.0), (rows.pitch, 9.0))), 0.0);
        assert_eq!(rows.bend(pair, ((0.0, 9.0), (900.0, 9.0))), BEND);
        let on_its_way = rows.bend(pair, ((0.0, 9.0), (900.0, 9.0 + rows.high)));
        assert!(on_its_way > 0.0 && on_its_way < BEND);
        let down = (id("GE-8JV"), id("YHN-3K"));
        assert_eq!(rows.bend(down, ((0.0, 9.0), (900.0, 9.0))), 0.0);
    }

    #[test]
    fn only_the_gates_within_a_row_are_left_out() {
        let with = rows("GE-8JV", 3, WIDE, &[]);
        let mut asked = with.asked.clone();
        asked.row_gates = false;
        let without = Rows::new(data(), asked, Some(&with));
        let (all, fewer) = (with.chart(data()), without.chart(data()));
        assert_eq!(all.nodes, fewer.nodes, "every system stays where it is");
        let far = |node: usize| with.distance[&all.nodes[node].system];
        let (level, between): (Vec<_>, Vec<_>) =
            all.gates.iter().partition(|g| far(g.a) == far(g.b));
        assert!(!level.is_empty());
        assert_eq!(fewer.gates, between);
        let to = id("3GD6-8");
        assert_eq!(with.way(data(), to), without.way(data(), to));
        // Nor does switching it off have anything slide.
        let slide = Slide::new(&all, &Seen::new(), &without, Instant::now());
        assert!(slide.is_none());
    }

    #[test]
    fn a_jump_during_a_slide_goes_on_from_there() {
        let start = Instant::now();
        let a = rows("HED-GP", 3, WIDE, &[]);
        let b = Rows::new(data(), asked("SV5-8N", 3, WIDE, &[]), Some(&a));
        let slide = Slide::new(&a.chart(data()), &Seen::new(), &b, start).unwrap();
        let (begins, seen) = slide.at(data(), &b, start);
        let system = id("SV5-8N");
        assert_eq!(place(&begins, system), place(&a.chart(data()), system));
        assert!(seen.values().any(|s| *s == 0.0) && seen.values().any(|s| *s == 1.0));
        let half = start + SLIDES / 2;
        assert!(!slide.is_over(half));
        let (on_its_way, seen) = slide.at(data(), &b, half);
        let c = Rows::new(data(), asked("F9E-KX", 3, WIDE, &[]), Some(&b));
        let next = Slide::new(&on_its_way, &seen, &c, half).unwrap();
        let (begins, faint) = next.at(data(), &c, half);
        for node in &on_its_way.nodes {
            assert_eq!(place(&begins, node.system), node.at);
            let of = |seen: &Seen| seen.get(&node.system).copied().unwrap_or(1.0);
            assert!((of(&faint) - of(&seen)).abs() < 1e-4);
        }
        let end = half + SLIDES;
        assert!(next.is_over(end));
        let (there, _) = next.at(data(), &c, end);
        assert_eq!(place(&there, system), place(&c.chart(data()), system));
    }

    #[test]
    fn nothing_slides_where_nothing_moves() {
        let now = Instant::now();
        let a = rows("HED-GP", 3, WIDE, &[]);
        assert!(Slide::new(&a.chart(data()), &Seen::new(), &a, now).is_none());
        let far = rows("Jita", 1, WIDE, &[]);
        let slide = Slide::new(&a.chart(data()), &Seen::new(), &far, now);
        assert!(slide.is_none(), "no system is in both");
    }

    #[test]
    fn views_have_keys() {
        for view in [View::Game, View::Rows] {
            assert_eq!(View::from_key(view.key()), Some(view));
        }
        assert_eq!(View::from_key("columns"), None);
    }
}
