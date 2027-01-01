//! Where the lines of Ansiblexes go on a chart. They're straight, or bent as
//! little as it takes to lead them around the systems between their ends: one
//! through a system would look like two that meet there.

use super::chart::{stub, Chart, Stub};
use crate::eve_data::universe::Universe;

type XY = (f32, f32);

/// How far off the straight way the middle of a line may be, as a share of its
/// length, the best first.
const BENDS: [f32; 11] = [
    0.0, 0.03, -0.03, 0.05, -0.05, 0.08, -0.08, 0.12, -0.12, 0.16, -0.16,
];
/// How near a line may come to a system that it doesn't stop at, as a share of
/// what's between neighbours.
const CLEAR: f32 = 0.16;
/// Where on a line that's looked at.
const LOOKS: usize = 40;

/// A line between two nodes of the chart: a curve drawn to `to`, in the
/// chart's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub a: XY,
    pub to: XY,
    pub b: XY,
}

impl Line {
    fn new(a: XY, b: XY, bend: f32) -> Line {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        // The curve goes half as far as what it's drawn to.
        let to = (
            (a.0 + b.0) / 2.0 + dy * bend * 2.0,
            (a.1 + b.1) / 2.0 - dx * bend * 2.0,
        );
        Line { a, to, b }
    }

    pub fn straighten(&mut self) {
        *self = Line::new(self.a, self.b, 0.0);
    }

    /// Where it is at `t`, from 0 to 1.
    pub fn at(&self, t: f32) -> XY {
        let (p, q, r) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
        let mix = |a: f32, to: f32, b: f32| p * a + q * to + r * b;
        (
            mix(self.a.0, self.to.0, self.b.0),
            mix(self.a.1, self.to.1, self.b.1),
        )
    }

    /// How near it comes to any of these places.
    fn nearest(&self, places: &[XY]) -> f32 {
        let on_it = (1..LOOKS).map(|i| self.at(i as f32 / LOOKS as f32));
        let far = |(x, y): XY| {
            let to = places.iter().map(move |p| (p.0 - x).hypot(p.1 - y));
            to.fold(f32::MAX, f32::min)
        };
        on_it.map(far).fold(f32::MAX, f32::min)
    }
}

/// The lines on a chart.
#[derive(Debug, Default)]
pub struct Lines {
    /// The systems they link, each pair once.
    pub links: Vec<(usize, usize)>,
    pub lines: Vec<Line>,
    /// The nodes each of them is between, in its order.
    pub ends: Vec<(usize, usize)>,
    /// Those with only one end on the chart: a piece towards the other, as a
    /// gate out of a region has.
    pub stubs: Vec<Stub>,
}

impl Lines {
    /// Where the Ansiblexes of a system lead.
    pub fn from(&self, system: usize) -> impl Iterator<Item = usize> + '_ {
        let other = move |&(a, b): &(usize, usize)| match system {
            s if s == a => Some(b),
            s if s == b => Some(a),
            _ => None,
        };
        self.links.iter().filter_map(other)
    }

    pub fn new(data: &Universe, chart: &Chart, links: &[(usize, usize)]) -> Lines {
        let mut lines = Lines {
            links: links.to_vec(),
            ..Lines::default()
        };
        for &(a, b) in links {
            match (chart.node(a), chart.node(b)) {
                (Some(a), Some(b)) => {
                    let (a, b) = match chart.nodes[a].at <= chart.nodes[b].at {
                        true => (a, b),
                        false => (b, a),
                    };
                    lines.lines.push(around(chart, a, b));
                    lines.ends.push((a, b));
                }
                (Some(inside), None) => lines.stubs.push(stub(data, inside, a, b)),
                (None, Some(inside)) => lines.stubs.push(stub(data, inside, b, a)),
                (None, None) => {}
            }
        }
        lines
    }
}

/// The line between two nodes with the first bend that's clear of all others,
/// or the one that's the furthest from them. `a` is the one further left, or
/// up, whichever end is told first.
fn around(chart: &Chart, a: usize, b: usize) -> Line {
    let (from, to) = (chart.nodes[a].at, chart.nodes[b].at);
    let far = (to.0 - from.0).hypot(to.1 - from.1);
    let middle = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    let others = chart.nodes.iter().enumerate();
    let others = others.filter(|(n, _)| *n != a && *n != b);
    let near = |at: &XY| (at.0 - middle.0).hypot(at.1 - middle.1) < far;
    let others: Vec<XY> = others.map(|(_, n)| n.at).filter(near).collect();
    let mut best: Option<(f32, Line)> = None;
    for bend in BENDS {
        let line = Line::new(from, to, bend);
        let clear = line.nearest(&others);
        if clear >= chart.spacing * CLEAR {
            return line;
        }
        if best.is_none_or(|(most, _)| clear > most) {
            best = Some((clear, line));
        }
    }
    best.map_or(Line::new(from, to, 0.0), |(_, line)| line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data;
    use crate::map::chart::Kind;

    #[test]
    fn lines_go_around_the_systems_between() {
        let data = eve_data::universe();
        let find = |name| data.find(name).unwrap();
        let catch = Chart::new(data, Kind::Region(data.systems[find("HED-GP")].region));
        let link = (find("8B-2YA"), find("K717-8"));
        let lines = Lines::new(data, &catch, &[link, (find("Jita"), find("Amarr"))]);
        assert!(lines.stubs.is_empty(), "neither end is on the chart");
        let [line] = lines.lines[..] else {
            panic!("one line");
        };
        let place = |system| catch.nodes[catch.node(system).unwrap()].at;
        let mut ends = [line.at(0.0), line.at(1.0)];
        if ends[0] != place(link.0) {
            ends.reverse();
        }
        assert_eq!(ends, [place(link.0), place(link.1)]);
        let (a, b) = lines.ends[0];
        assert_eq!((line.a, line.b), (catch.nodes[a].at, catch.nodes[b].at));
        let others = catch.nodes.iter().map(|n| n.at);
        let others: Vec<XY> = others.filter(|p| *p != line.a && *p != line.b).collect();
        assert_eq!(lines.from(link.0).collect::<Vec<_>>(), [link.1]);
        assert!(line.nearest(&others) >= catch.spacing * CLEAR);
        // The straight way isn't clear of them.
        assert!(Line::new(line.a, line.b, 0.0).nearest(&others) < catch.spacing * CLEAR);
    }

    #[test]
    fn a_line_out_of_the_region_is_a_piece() {
        let data = eve_data::universe();
        let find = |name| data.find(name).unwrap();
        let catch = Chart::new(data, Kind::Region(data.systems[find("HED-GP")].region));
        let lines = Lines::new(data, &catch, &[(find("G7AQ-7"), find("UL-7I8"))]);
        assert!(lines.lines.is_empty());
        let [out] = &lines.stubs[..] else {
            panic!("one piece");
        };
        assert_eq!(catch.nodes[out.inside].system, find("UL-7I8"));
        assert_eq!(out.outside, find("G7AQ-7"));
    }
}
