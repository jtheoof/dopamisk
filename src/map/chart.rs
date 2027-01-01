//! What a map shows, and the camera over it: all of New Eden, one
//! region, or the systems around one. No gpui here: the window draws what
//! this module works out.

use crate::eve_data::universe::{Space, Universe};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    NewEden,
    /// By its ID.
    Region(u32),
    /// The systems up to `jumps` from `centre`: as on the game's map,
    /// those of other regions moved up to the gates that lead there.
    Nearby {
        centre: usize,
        jumps: u32,
    },
    /// The same systems, a row per jump (see [`super::rows`]). It's laid out
    /// for the window, in its pixels: at a scale of 1 it fits.
    Rows {
        centre: usize,
        jumps: u32,
    },
}

/// A system on the chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    /// Its index in `Universe::systems`.
    pub system: usize,
    /// In the chart's units, y down.
    pub at: (f32, f32),
}

/// What a gate crosses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crosses {
    Nothing,
    Constellation,
    Region,
}

/// A gate between two nodes, by their index in `Chart::nodes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    pub a: usize,
    pub b: usize,
    pub crosses: Crosses,
}

/// A gate leaving the chart's region, drawn as a short dashed stub from
/// the node `inside` towards the system `outside`.
#[derive(Debug, Clone, PartialEq)]
pub struct Stub {
    pub inside: usize,
    pub outside: usize,
    /// Unit vector from `inside` towards `outside`, y down.
    pub dir: (f32, f32),
}

/// min x, min y, max x, max y.
pub type Box2 = (f32, f32, f32, f32);

pub struct Chart {
    pub kind: Kind,
    pub nodes: Vec<Node>,
    pub gates: Vec<Gate>,
    pub stubs: Vec<Stub>,
    /// The middle of each region, for its name: New Eden only.
    pub regions: Vec<(u32, (f32, f32))>,
    pub bounds: Box2,
    /// How far apart neighbours usually are, in the chart's units: what
    /// tells how much detail there's room for.
    pub spacing: f32,
    node_of: HashMap<usize, usize>,
}

/// Between neighbours on CCP's layout, in its units.
const LAYOUT_SPACING: f32 = 650.0;
/// Between two systems of a row, and two rows, around a system.
const COLUMN: f32 = 110.0;
const ROW: f32 = 110.0;
/// Every other system of a row is this much lower, so that a gate along
/// the row doesn't go through those between its ends.
const STAGGER: f32 = 34.0;

impl Chart {
    pub fn new(data: &Universe, kind: Kind) -> Self {
        match kind {
            Kind::NewEden => Self::new_eden(data),
            Kind::Region(region) => Self::region(data, region),
            Kind::Nearby { centre, jumps } | Kind::Rows { centre, jumps } => {
                Self::nearby(data, centre, jumps)
            }
        }
    }

    pub(super) fn build(data: &Universe, kind: Kind, nodes: Vec<Node>, spacing: f32) -> Self {
        let node_of: HashMap<usize, usize> = nodes
            .iter()
            .enumerate()
            .map(|(n, s)| (s.system, n))
            .collect();
        let gates = (data.gates.iter())
            .filter_map(|(a, b)| {
                let (sa, sb) = (&data.systems[*a], &data.systems[*b]);
                let crosses = if sa.region != sb.region {
                    Crosses::Region
                } else if sa.constellation != sb.constellation {
                    Crosses::Constellation
                } else {
                    Crosses::Nothing
                };
                Some(Gate {
                    a: *node_of.get(a)?,
                    b: *node_of.get(b)?,
                    crosses,
                })
            })
            .collect();
        Chart {
            kind,
            bounds: bounds(nodes.iter().map(|n| n.at)),
            nodes,
            gates,
            stubs: Vec::new(),
            regions: Vec::new(),
            spacing,
            node_of,
        }
    }

    fn on_layout(data: &Universe, keep: impl Fn(u32) -> bool) -> Vec<Node> {
        let place = |(system, s): (usize, &crate::eve_data::universe::System)| {
            let at = s.map.filter(|_| keep(s.region))?;
            Some(Node { system, at })
        };
        data.systems.iter().enumerate().filter_map(place).collect()
    }

    fn new_eden(data: &Universe) -> Self {
        let nodes = Self::on_layout(data, |_| true);
        let mut chart = Self::build(data, Kind::NewEden, nodes, LAYOUT_SPACING);
        let known = data.regions.iter().filter(|r| r.space() == Space::Known);
        for region in known {
            let systems = (chart.nodes.iter())
                .filter(|n| data.systems[n.system].region == region.id)
                .map(|n| n.at);
            let (mut sum, mut n) = ((0.0, 0.0), 0.0);
            for (x, y) in systems {
                sum = (sum.0 + x, sum.1 + y);
                n += 1.0;
            }
            if n > 0.0 {
                chart.regions.push((region.id, (sum.0 / n, sum.1 / n)));
            }
        }
        chart
    }

    fn region(data: &Universe, region: u32) -> Self {
        let nodes = Self::on_layout(data, |r| r == region);
        let mut chart = Self::build(data, Kind::Region(region), nodes, LAYOUT_SPACING);
        for &(a, b) in &data.gates {
            let stub = match (chart.node_of.get(&a), chart.node_of.get(&b)) {
                (Some(&inside), None) => stub(data, inside, a, b),
                (None, Some(&inside)) => stub(data, inside, b, a),
                _ => continue,
            };
            chart.stubs.push(stub);
        }
        chart
    }

    /// Those of the centre's region where the game's map has them. CCP lays
    /// out each region by itself, so the part of another region keeps its
    /// shape and is moved up to the gate it's entered by, in that gate's
    /// direction, and further out until it's over nothing. Off the game's
    /// map (wormholes), a row per jump.
    fn nearby(data: &Universe, centre: usize, jumps: u32) -> Self {
        let distance = data.jumps([centre], jumps);
        let Some(home) = data.systems[centre]
            .map
            .map(|_| data.systems[centre].region)
        else {
            return Self::rows(data, centre, jumps, &distance);
        };
        let at = |s: usize| data.systems[s].xy();
        // In the order they're met, so that it's the same every time.
        let mut systems: Vec<usize> = distance.keys().copied().collect();
        systems.sort_by_key(|s| (distance[s], data.systems[*s].name.as_str()));
        systems.retain(|&s| data.systems[s].map.is_some());
        let mut placed: HashMap<usize, (f32, f32)> = HashMap::new();
        let mut grid = Grid::default();
        for &s in systems.iter().filter(|&&s| data.systems[s].region == home) {
            placed.insert(s, at(s));
            grid.add(at(s));
        }
        let mut regions: Vec<u32> = systems.iter().map(|&s| data.systems[s].region).collect();
        regions.dedup();
        regions.sort_unstable();
        regions.dedup();
        regions.retain(|&r| r != home);
        let mut neighbours: HashMap<usize, Vec<usize>> = HashMap::new();
        for &(a, b) in &data.gates {
            if distance.contains_key(&a) && distance.contains_key(&b) {
                neighbours.entry(a).or_default().push(b);
                neighbours.entry(b).or_default().push(a);
            }
        }
        while !regions.is_empty() {
            // The nearest system of a region not placed yet, by a gate from
            // one that is.
            let entry = systems.iter().find_map(|&inside| {
                let region = data.systems[inside].region;
                if !regions.contains(&region) {
                    return None;
                }
                let from = neighbours.get(&inside)?.iter();
                let from = from.filter(|o| placed.contains_key(o)).min()?;
                Some((region, *from, inside))
            });
            let Some((region, from, inside)) = entry else {
                break;
            };
            regions.retain(|&r| r != region);
            let part: Vec<usize> = (systems.iter().copied())
                .filter(|&s| data.systems[s].region == region)
                .collect();
            let ((fx, fy), (ix, iy)) = (at(from), at(inside));
            let (dx, dy) = (ix - fx, iy - fy);
            let len = dx.hypot(dy);
            let (dx, dy) = if len > 0.0 {
                (dx / len, dy / len)
            } else {
                (1.0, 0.0)
            };
            let (sx, sy) = placed[&from];
            let moved = |far: f32| {
                let to = (sx + dx * far - ix, sy + dy * far - iy);
                let to = move |s: usize| (at(s).0 + to.0, at(s).1 + to.1);
                part.iter().map(move |&s| (s, to(s)))
            };
            let mut far = LAYOUT_SPACING * 1.3;
            for _ in 0..60 {
                if moved(far).all(|(_, xy)| grid.is_free(xy)) {
                    break;
                }
                far += LAYOUT_SPACING / 2.0;
            }
            for (s, xy) in moved(far) {
                placed.insert(s, xy);
                grid.add(xy);
            }
        }
        let nodes = (systems.iter())
            .filter_map(|s| {
                Some(Node {
                    system: *s,
                    at: *placed.get(s)?,
                })
            })
            .collect();
        Self::build(data, Kind::Nearby { centre, jumps }, nodes, LAYOUT_SPACING)
    }

    /// A row per jump, the centre at the top, each system near those it
    /// leads from so that gates cross little.
    fn rows(data: &Universe, centre: usize, jumps: u32, distance: &HashMap<usize, u32>) -> Self {
        let mut rows: Vec<Vec<usize>> = vec![Vec::new(); jumps as usize + 1];
        for (&system, &n) in distance {
            rows[n as usize].push(system);
        }
        let mut neighbours: HashMap<usize, Vec<usize>> = HashMap::new();
        for &(a, b) in &data.gates {
            if distance.contains_key(&a) && distance.contains_key(&b) {
                neighbours.entry(a).or_default().push(b);
                neighbours.entry(b).or_default().push(a);
            }
        }
        let mut x: HashMap<usize, f32> = HashMap::new();
        let mut nodes = Vec::with_capacity(distance.len());
        for (n, row) in rows.iter_mut().enumerate() {
            // Where those a jump nearer are, on average.
            let pull = |s: usize, x: &HashMap<usize, f32>| {
                let from = neighbours.get(&s).into_iter().flatten();
                let from: Vec<f32> = from.filter_map(|f| x.get(f).copied()).collect();
                from.iter().sum::<f32>() / from.len().max(1) as f32
            };
            let mut pulled: Vec<(f32, usize)> = row.iter().map(|&s| (pull(s, &x), s)).collect();
            pulled.sort_by(|a, b| {
                let by_name = || data.systems[a.1].name.cmp(&data.systems[b.1].name);
                a.0.total_cmp(&b.0).then_with(by_name)
            });
            let left = -(pulled.len().saturating_sub(1) as f32) * COLUMN / 2.0;
            for (i, (_, system)) in pulled.into_iter().enumerate() {
                let lower = if i % 2 == 1 { STAGGER } else { 0.0 };
                let at = (left + i as f32 * COLUMN, n as f32 * ROW + lower);
                x.insert(system, at.0);
                nodes.push(Node { system, at });
            }
        }
        Self::build(data, Kind::Nearby { centre, jumps }, nodes, COLUMN)
    }

    /// A system's node, if it's on the chart.
    pub fn node(&self, system: usize) -> Option<usize> {
        self.node_of.get(&system).copied()
    }

    /// The node nearest to a place on the chart, no further than `within`.
    pub fn nearest(&self, (x, y): (f32, f32), within: f32) -> Option<usize> {
        let far = |n: &Node| (n.at.0 - x).powi(2) + (n.at.1 - y).powi(2);
        (self.nodes.iter().enumerate())
            .map(|(i, n)| (i, far(n)))
            .filter(|(_, d)| *d <= within * within)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

/// Where systems are, in squares of the layout's spacing, to tell quickly
/// whether a place is too near one.
#[derive(Default)]
struct Grid(HashMap<(i32, i32), Vec<(f32, f32)>>);

impl Grid {
    fn cell((x, y): (f32, f32)) -> (i32, i32) {
        (
            (x / LAYOUT_SPACING).floor() as i32,
            (y / LAYOUT_SPACING).floor() as i32,
        )
    }

    fn add(&mut self, at: (f32, f32)) {
        self.0.entry(Self::cell(at)).or_default().push(at);
    }

    /// Nothing within most of a gate's length.
    fn is_free(&self, at: (f32, f32)) -> bool {
        let near = LAYOUT_SPACING * 0.8;
        let (cx, cy) = Self::cell(at);
        let cells = (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y)));
        let mut there = cells.filter_map(|c| self.0.get(&c)).flatten();
        there.all(|&(x, y)| (x - at.0).hypot(y - at.1) > near)
    }
}

fn bounds(places: impl Iterator<Item = (f32, f32)>) -> Box2 {
    let grow = |b: Option<Box2>, (x, y): (f32, f32)| {
        let b = b.unwrap_or((x, y, x, y));
        Some((b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y)))
    };
    places.fold(None, grow).unwrap_or((0.0, 0.0, 1.0, 1.0))
}

pub(super) fn stub(data: &Universe, inside: usize, from: usize, outside: usize) -> Stub {
    let ((ax, ay), (bx, by)) = (data.systems[from].xy(), data.systems[outside].xy());
    let (dx, dy) = (bx - ax, by - ay);
    let len = dx.hypot(dy);
    let dir = if len > 0.0 {
        (dx / len, dy / len)
    } else {
        (1.0, 0.0)
    };
    Stub {
        inside,
        outside,
        dir,
    }
}

/// Where the map looks: `centre` in the chart's units, `scale` in pixels
/// per unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub centre: (f32, f32),
    pub scale: f32,
}

/// Room left around a chart when fitting it, in pixels: enough for the
/// names at its edges, and a region's stubs.
const FIT_MARGIN: (f32, f32) = (90.0, 50.0);
const STUB_MARGIN: (f32, f32) = (170.0, 100.0);
/// Neighbours are at most so far apart, in pixels: when fitting a small
/// chart, and when zooming in.
const FIT_GAP: f32 = 130.0;
pub const MAX_GAP: f32 = 400.0;

impl Camera {
    /// The whole chart in a `w` × `h` pixel view.
    pub fn fit(chart: &Chart, w: f32, h: f32) -> Self {
        let (x0, y0, x1, y1) = chart.bounds;
        if let Kind::Rows { .. } = chart.kind {
            // Its places are the window's.
            return Self {
                centre: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
                scale: 1.0,
            };
        }
        let margin = if chart.stubs.is_empty() {
            FIT_MARGIN
        } else {
            STUB_MARGIN
        };
        let room = |size: f32, margin: f32| (size - 2.0 * margin).max(size / 2.0).max(1.0);
        let across = room(w, margin.0) / (x1 - x0).max(1.0);
        let scale = across.min(room(h, margin.1) / (y1 - y0).max(1.0));
        Self {
            centre: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
            scale: scale.min(FIT_GAP / chart.spacing),
        }
    }

    /// Close enough to `at` to read the names around it. Those of rows can
    /// always be read.
    pub fn close_to(self, at: (f32, f32), chart: &Chart) -> Self {
        let scale = match chart.kind {
            Kind::Rows { .. } => self.scale,
            _ => self.scale.max(FIT_GAP / chart.spacing),
        };
        Self { centre: at, scale }
    }

    /// What was in the middle goes so many pixels left and up of it.
    pub fn aside(self, (left, up): (f32, f32)) -> Self {
        let (x, y) = self.centre;
        Self {
            centre: (x + left / self.scale, y + up / self.scale),
            ..self
        }
    }

    pub fn to_screen(self, (x, y): (f32, f32), w: f32, h: f32) -> (f32, f32) {
        (
            w / 2.0 + (x - self.centre.0) * self.scale,
            h / 2.0 + (y - self.centre.1) * self.scale,
        )
    }

    /// What's at pixel (`px`, `py`), in the chart's units.
    pub fn to_chart(self, (px, py): (f32, f32), w: f32, h: f32) -> (f32, f32) {
        (
            self.centre.0 + (px - w / 2.0) / self.scale,
            self.centre.1 + (py - h / 2.0) / self.scale,
        )
    }

    /// How far apart neighbours are on screen, in pixels.
    pub fn gap(self, chart: &Chart) -> f32 {
        self.scale * chart.spacing
    }

    /// Rows fill the window, whatever it's zoomed to: no further out than
    /// where they fit, and nothing past their edges. Others stay as they are.
    pub fn held(self, chart: &Chart) -> Self {
        if !matches!(chart.kind, Kind::Rows { .. }) {
            return self;
        }
        let (x0, y0, x1, y1) = chart.bounds;
        let scale = self.scale.clamp(1.0, (MAX_GAP / chart.spacing).max(1.0));
        let hold = |at: f32, from: f32, to: f32| {
            let half = (to - from) / 2.0;
            let free = half - half / scale;
            at.clamp(from + half - free, from + half + free)
        };
        Self {
            centre: (hold(self.centre.0, x0, x1), hold(self.centre.1, y0, y1)),
            scale,
        }
    }

    /// Move the map by a drag of `dx`, `dy` pixels, never off the chart.
    pub fn pan(self, dx: f32, dy: f32, chart: &Chart) -> Self {
        let (x0, y0, x1, y1) = chart.bounds;
        let x = (self.centre.0 - dx / self.scale).clamp(x0, x1);
        let y = (self.centre.1 - dy / self.scale).clamp(y0, y1);
        Self {
            centre: (x, y),
            ..self
        }
        .held(chart)
    }

    /// Zoom by `factor`, keeping what's under pixel `at` in place: out to
    /// half of `fitted`, or to where rows fit, in until neighbours are far
    /// apart.
    pub fn zoom_at(
        self,
        factor: f32,
        at: (f32, f32),
        (w, h): (f32, f32),
        fitted: f32,
        chart: &Chart,
    ) -> Self {
        let most = (MAX_GAP / chart.spacing).max(fitted);
        let least = match chart.kind {
            Kind::Rows { .. } => fitted,
            _ => fitted * 0.5,
        };
        let scale = (self.scale * factor).clamp(least, most);
        let (mx, my) = self.to_chart(at, w, h);
        Self {
            centre: (mx - (at.0 - w / 2.0) / scale, my - (at.1 - h / 2.0) / scale),
            scale,
        }
        .held(chart)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> &'static Universe {
        crate::eve_data::universe()
    }

    fn region(name: &str) -> Chart {
        let data = data();
        let id = data.regions.iter().find(|r| r.name == name).unwrap().id;
        Chart::new(data, Kind::Region(id))
    }

    #[test]
    fn catch_has_its_systems_gates_and_stubs() {
        let data = data();
        let chart = region("Catch");
        let has = |name: &str| chart.node(data.find(name).unwrap()).is_some();
        assert!(has("HED-GP"));
        assert!(!has("Keberz"), "Keberz is in Khanid");
        assert!(chart
            .stubs
            .iter()
            .any(|s| data.systems[s.outside].name == "Keberz"));
        for s in &chart.stubs {
            assert!(chart.node(s.outside).is_none());
            assert!((s.dir.0.hypot(s.dir.1) - 1.0).abs() < 1e-4);
        }
        let any = |c| chart.gates.iter().any(|g| g.crosses == c);
        assert!(any(Crosses::Nothing) && any(Crosses::Constellation));
        assert!(!any(Crosses::Region), "those are stubs");
    }

    #[test]
    fn new_eden_has_every_system_gate_and_region_name() {
        let data = data();
        let chart = Chart::new(data, Kind::NewEden);
        let known = data.systems.iter().filter(|s| s.map.is_some()).count();
        assert_eq!(chart.nodes.len(), known);
        assert!(chart.gates.len() > 6500 && chart.stubs.is_empty());
        assert!(chart.gates.iter().any(|g| g.crosses == Crosses::Region));
        assert!(chart.regions.len() >= 65, "{}", chart.regions.len());
    }

    #[test]
    fn nearby_is_the_game_map_with_other_regions_at_their_gates() {
        let data = data();
        let centre = data.find("V-3YG7").unwrap();
        let chart = Chart::new(data, Kind::Nearby { centre, jumps: 5 });
        let jumps = data.jumps([centre], 5);
        assert_eq!(chart.nodes.len(), jumps.len());
        let home = data.systems[centre].region;
        let place = |c: &Chart, s| c.nodes[c.node(s).unwrap()].at;
        let others: Vec<usize> = jumps
            .keys()
            .copied()
            .filter(|&s| data.systems[s].region != home)
            .collect();
        assert!(!others.is_empty(), "Curse and Stain are near");
        for (&s, _) in jumps
            .iter()
            .filter(|(s, _)| data.systems[**s].region == home)
        {
            assert_eq!(
                place(&chart, s),
                data.systems[s].xy(),
                "as on its region's tab"
            );
        }
        // The others keep their shape, and are near the systems they lead
        // from: no further than a few gates.
        let curse = |s: &usize| data.region(data.systems[*s].region).unwrap().name == "Curse";
        let curse: Vec<usize> = others.iter().copied().filter(curse).collect();
        let (a, b) = (curse[0], curse[1]);
        let shift = |s| {
            let (p, q) = (place(&chart, s), data.systems[s].xy());
            ((p.0 - q.0).round(), (p.1 - q.1).round())
        };
        assert_eq!(shift(a), shift(b));
        let (w, h) = (
            chart.bounds.2 - chart.bounds.0,
            chart.bounds.3 - chart.bounds.1,
        );
        assert!(w.max(h) < 20.0 * LAYOUT_SPACING, "{w} x {h}");
        // None too near another.
        for (i, n) in chart.nodes.iter().enumerate() {
            for m in &chart.nodes[i + 1..] {
                let far = (n.at.0 - m.at.0).hypot(n.at.1 - m.at.1);
                let same = data.systems[n.system].region == data.systems[m.system].region;
                assert!(same || far > LAYOUT_SPACING * 0.8, "{far}");
            }
        }
        // The same every time: HashMaps don't keep an order.
        let again = Chart::new(data, Kind::Nearby { centre, jumps: 5 });
        assert!(jumps.keys().all(|&s| place(&chart, s) == place(&again, s)));
    }

    #[test]
    fn nearby_off_the_game_map_has_a_row_per_jump() {
        let data = data();
        let centre = data.find("Jita").unwrap();
        let jumps = data.jumps([centre], 3);
        let chart = Chart::rows(data, centre, 3, &jumps);
        assert_eq!(chart.nodes.len(), jumps.len());
        for node in &chart.nodes {
            let row = jumps[&node.system] as f32 * ROW;
            assert!(node.at.1 == row || node.at.1 == row + STAGGER);
        }
        let mut places: Vec<_> = chart
            .nodes
            .iter()
            .map(|n| (n.at.0 as i32, n.at.1 as i32))
            .collect();
        places.sort_unstable();
        places.dedup();
        assert_eq!(places.len(), chart.nodes.len(), "none over another");
        // The same every time: HashMaps don't keep an order.
        let again = Chart::rows(data, centre, 3, &jumps);
        let place = |c: &Chart, s| c.nodes[c.node(s).unwrap()].at;
        assert!(jumps.keys().all(|&s| place(&chart, s) == place(&again, s)));
    }

    #[test]
    fn nearest_system() {
        let chart = region("Catch");
        let (x, y) = chart.nodes[3].at;
        assert_eq!(chart.nearest((x + 5.0, y - 5.0), 100.0), Some(3));
        assert_eq!(chart.nearest((x + 1e6, y), 100.0), None);
    }

    #[test]
    fn fit_shows_the_whole_chart() {
        let chart = region("Catch");
        for (w, h) in [(1200.0, 800.0), (320.0, 200.0)] {
            let cam = Camera::fit(&chart, w, h);
            for node in &chart.nodes {
                let (x, y) = cam.to_screen(node.at, w, h);
                assert!((0.0..=w).contains(&x) && (0.0..=h).contains(&y));
            }
        }
        // A system alone isn't blown up to fill the window.
        let data = data();
        let centre = data.find("Jita").unwrap();
        let alone = Chart::new(data, Kind::Nearby { centre, jumps: 0 });
        assert!(Camera::fit(&alone, 1200.0, 800.0).gap(&alone) <= FIT_GAP);
    }

    #[test]
    fn aside_leaves_room() {
        let chart = region("Catch");
        let (w, h) = (1200.0, 800.0);
        // For something 300 px wide at the right.
        let cam = Camera::fit(&chart, w - 300.0, h).aside((150.0, 0.0));
        for node in &chart.nodes {
            let (x, _) = cam.to_screen(node.at, w, h);
            assert!((0.0..=w - 300.0).contains(&x));
        }
        let at = chart.nodes[0].at;
        let cam = cam.close_to(at, &chart).aside((150.0, 40.0));
        let (x, y) = cam.to_screen(at, w, h);
        assert!((x - 450.0).abs() < 0.1 && (y - 360.0).abs() < 0.1);
    }

    #[test]
    fn zoom_keeps_what_is_under_the_pointer() {
        let chart = region("Catch");
        let (w, h) = (1200.0, 800.0);
        let cam = Camera::fit(&chart, w, h);
        let pointer = (900.0, 200.0);
        let before = cam.to_chart(pointer, w, h);
        let after = cam.zoom_at(1.5, pointer, (w, h), cam.scale, &chart);
        let (x, y) = after.to_screen(before, w, h);
        assert!((x - pointer.0).abs() < 0.1 && (y - pointer.1).abs() < 0.1);
        let out = cam.zoom_at(1e-6, pointer, (w, h), cam.scale, &chart);
        assert!((out.scale - cam.scale * 0.5).abs() < 1e-6);
    }

    #[test]
    fn pan_follows_the_drag_and_stays_on_the_chart() {
        let chart = region("Catch");
        let cam = Camera::fit(&chart, 1200.0, 800.0);
        let at = cam.centre;
        let (x, y) = cam.pan(20.0, -8.0, &chart).to_screen(at, 1200.0, 800.0);
        assert!((x - 620.0).abs() < 0.1 && (y - 392.0).abs() < 0.1);
        let far = cam.pan(1e9, 0.0, &chart);
        assert_eq!(far.centre.0, chart.bounds.0);
    }
}
