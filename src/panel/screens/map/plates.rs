//! The player's things where there's no room by a name for them, as when
//! the map is zoomed out (docs/design.md, Map): icons beside the ring of
//! their system, a plate each, though nothing is drawn under them.
//! Those of systems close together are one, with a count. Where they go is
//! worked out here; the canvas gives them what's in their way.

use gpui::{Bounds, Corners, Pixels, ShapedLine, Window};

use super::canvas::{icon, square_at, Area, Taken, XY};
use super::own::{self, Face, Own};
use crate::map::popup::overlaps;
use crate::panel::tokens::{Rgb, Tokens};

/// The side of an icon, and of a portrait.
const ICON: f32 = 12.0;
const FACE: f32 = 18.0;
/// How high a plate is, and one with portraits.
const HIGH: f32 = 16.0;
const HIGH_FACES: f32 = 20.0;
/// Around them; between a sign and its count; between two signs.
const PAD: f32 = 1.0;
const BEFORE_COUNT: f32 = 2.0;
const BETWEEN: f32 = 4.0;
/// How far the background goes around them: they're told from what's behind.
const OUTLINE: f32 = 1.25;
/// How far from its system a plate may be, the nearest first.
const ASIDE: [f32; 11] = [
    2.0, 5.0, 9.0, 14.0, 20.0, 28.0, 38.0, 50.0, 64.0, 80.0, 100.0,
];
/// Nearer than this it's plain whose they are; else a line says it.
const NEAR: f32 = 7.0;
/// So many pixels further away are as bad as being on a system, or on a
/// piece of a gate.
const DOT_COST: usize = 40;
const GATE_COST: usize = 8;
/// To its right, under it, left and over it, then between those: in
/// steps of 15 degrees.
const TURNS: [u8; 24] = [
    0, 6, 12, 18, 3, 9, 15, 21, 1, 5, 7, 11, 13, 17, 19, 23, 2, 4, 8, 10, 14, 16, 20, 22,
];

/// What a plate tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Characters,
    Own(Own),
}

impl Sign {
    fn picture(self) -> (&'static str, &'static [u8]) {
        match self {
            Sign::Characters => own::PILOT,
            Sign::Own(own) => own.picture(),
        }
    }

    pub fn ink(self, t: &Tokens) -> Rgb {
        match self {
            Sign::Characters => t.primary,
            Sign::Own(_) => t.text_strong,
        }
    }

    /// In the order of the options.
    fn rank(self) -> u8 {
        match self {
            Sign::Own(Own::Home) => 0,
            Sign::Characters => 1,
            Sign::Own(Own::Clone) => 2,
            Sign::Own(Own::Assets) => 3,
        }
    }
}

/// How many there are of each.
pub type Signs = Vec<(Sign, usize)>;

/// Systems that share a plate.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// Nodes of the chart. The first is the one the icons are beside: the one
    /// in the middle, of those with more than characters if there are any.
    pub nodes: Vec<usize>,
    pub at: XY,
    pub signs: Signs,
}

impl Group {
    /// Nothing but assets.
    pub fn is_assets(&self) -> bool {
        has_assets_alone(&self.signs)
    }
}

fn has_assets_alone(signs: &Signs) -> bool {
    let mut signs = signs.iter();
    signs.all(|(sign, _)| *sign == Sign::Own(Own::Assets))
}

/// Whether there's more than characters: a home, a clone or assets.
pub fn has_places(signs: &Signs) -> bool {
    signs.iter().any(|(sign, _)| *sign != Sign::Characters)
}

/// A system with something: its node, where that is, and what.
pub type There = (usize, XY, Signs);

fn far((ax, ay): XY, (bx, by): XY) -> f32 {
    (bx - ax).hypot(by - ay)
}

/// Those no further than `within` from the first of a group are in it.
/// It goes by distances alone, so that groups stay while the map is dragged.
/// Those with assets alone join last, and are last.
pub fn groups(there: &[There], within: f32) -> Vec<Group> {
    let mut groups: Vec<Vec<&There>> = Vec::new();
    let some = there.iter().filter(|(_, _, signs)| !signs.is_empty());
    let (assets, others): (Vec<&There>, Vec<&There>) =
        some.partition(|(_, _, signs)| has_assets_alone(signs));
    for one in others.into_iter().chain(assets) {
        let near = groups.iter_mut().filter(|g| far(g[0].1, one.1) < within);
        match near.min_by(|a, b| far(a[0].1, one.1).total_cmp(&far(b[0].1, one.1))) {
            Some(group) => group.push(one),
            None => groups.push(vec![one]),
        }
    }
    groups.into_iter().map(merged).collect()
}

fn merged(mut group: Vec<&There>) -> Group {
    let n = group.len() as f32;
    let sum = |(x, y): XY, there: &&There| (x + there.1 .0, y + there.1 .1);
    let (x, y) = group.iter().fold((0.0, 0.0), sum);
    let middle = (x / n, y / n);
    // One with a ring, if there's any: the icons are beside that.
    let bare = |one: &There| !has_places(&one.2);
    group.sort_by(|a, b| {
        let nearer = far(a.1, middle).total_cmp(&far(b.1, middle));
        bare(a).cmp(&bare(b)).then(nearer)
    });
    let mut signs: Signs = Vec::new();
    for (sign, count) in group.iter().flat_map(|(_, _, signs)| signs) {
        match signs.iter_mut().find(|(s, _)| s == sign) {
            Some((_, sum)) => *sum += count,
            None => signs.push((*sign, *count)),
        }
    }
    signs.sort_by_key(|(sign, _)| sign.rank());
    Group {
        nodes: group.iter().map(|(node, ..)| *node).collect(),
        at: group[0].1,
        signs,
    }
}

/// The rings of what's reported: nothing of a plate goes over one.
pub type Ring = (XY, f32);

/// What's in the way of plates.
pub struct InTheWay<'a> {
    pub taken: &'a Taken,
    pub rings: &'a [Ring],
    /// Systems, if they're far enough apart to keep off them.
    pub dots: Option<&'a Taken>,
    /// Pieces of the lines between them, all along.
    pub gates: &'a Taken,
}

fn meets(ring: &Ring, area: Area) -> bool {
    let &((x, y), r) = ring;
    overlaps(area, ((x - r, y - r), (x + r, y + r)))
}

/// Whether the line from `a` to `b` goes through a ring.
fn crosses(ring: &Ring, a: XY, b: XY) -> bool {
    let &(at, r) = ring;
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let along = match long > 0.0 {
        true => (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / long).clamp(0.0, 1.0),
        false => 0.0,
    };
    far(at, (a.0 + dx * along, a.1 + dy * along)) < r
}

/// The line from a system, `r` in radius with its rings, to its plate.
fn line_to((x, y): XY, r: f32, ((left, top), (right, bottom)): Area) -> (XY, XY) {
    let end = (x.clamp(left, right), y.clamp(top, bottom));
    let long = far((x, y), end).max(0.1);
    let part = (r / long).min(1.0);
    ((x + (end.0 - x) * part, y + (end.1 - y) * part), end)
}

/// Where a plate of this size goes, by a system `r` in radius with its
/// rings: near it, and where it covers least.
pub fn place(at: XY, r: f32, (w, h): XY, way: &InTheWay) -> Area {
    let mut best: Option<(usize, Area)> = None;
    for aside in ASIDE {
        // What's further away can't be better.
        if best.is_some_and(|(least, _)| least <= aside as usize) {
            break;
        }
        for turn in TURNS {
            let (sin, cos) = (f32::from(turn) * 15.0).to_radians().sin_cos();
            let x = at.0 + cos * (r + aside + w / 2.0) - w / 2.0;
            let y = at.1 + sin * (r + aside + h / 2.0) - h / 2.0;
            let area = ((x, y), (x + w, y + h));
            let (from, to) = line_to(at, r, area);
            let others = way.rings.iter().filter(|ring| ring.0 != at);
            let over = way.rings.iter().filter(|ring| meets(ring, area)).count()
                + others.filter(|ring| crosses(ring, from, to)).count();
            let dots = way.dots.map_or(0, |dots| dots.count(area));
            let soft = dots * DOT_COST + way.gates.count(area) * GATE_COST;
            let cost = over * 1_000_000 + way.taken.count(area) * 10_000 + soft + aside as usize;
            if best.is_none_or(|(least, _)| cost < least) {
                best = Some((cost, area));
            }
        }
    }
    best.map_or((at, at), |(_, area)| area)
}

/// A plate as it's drawn.
pub struct Plate {
    pub group: Group,
    /// In place of the characters' sign, on the map of a region.
    pub faces: Vec<Face>,
    /// The number after each sign, if there's more than one, and the same in
    /// the background's colour.
    pub counts: Vec<Option<[ShapedLine; 2]>>,
    pub area: Area,
    /// How far its system goes, with its rings.
    pub r: f32,
}

impl Plate {
    /// The parts, each with how far right it is: a face, a sign, a count.
    fn parts(&self) -> (Vec<(Part<'_>, f32)>, f32) {
        let mut parts = Vec::new();
        let mut x = PAD;
        for ((sign, _), count) in self.group.signs.iter().zip(&self.counts) {
            if *sign == Sign::Characters && !self.faces.is_empty() {
                for face in &self.faces {
                    parts.push((Part::Face(face), x));
                    x += FACE + 1.0;
                }
                x -= 1.0;
            } else {
                parts.push((Part::Sign(*sign), x));
                x += ICON;
            }
            if let Some(count) = count {
                x += BEFORE_COUNT;
                parts.push((Part::Count(count), x));
                x += f32::from(count[0].width);
            }
            x += BETWEEN;
        }
        (parts, x - BETWEEN + PAD)
    }

    pub fn size(&self) -> XY {
        let high = match self.faces.is_empty() {
            true => HIGH,
            false => HIGH_FACES,
        };
        (self.parts().1.ceil(), high)
    }

    /// To its system, if it isn't right by it.
    pub fn line(&self) -> Option<(XY, XY)> {
        let (from, to) = line_to(self.group.at, self.r, self.area);
        (far(from, to) > NEAR).then_some((from, to))
    }

    /// Its parts, and where each goes: a square, but for a count the place of
    /// its text.
    fn placed(&self, (dx, dy): XY) -> Vec<(Part<'_>, Bounds<Pixels>)> {
        let ((x, y), (_, bottom)) = self.area;
        let (x, y, high) = (x.round() + dx, y.round() + dy, bottom - y);
        let side = |part: &Part| match part {
            Part::Face(_) => FACE,
            Part::Sign(_) => ICON,
            Part::Count(_) => high,
        };
        let parts = self.parts().0.into_iter().map(|(part, right)| {
            let side = side(&part);
            let at = square_at((x + right, y + (high - side) / 2.0), side);
            (part, at)
        });
        parts.collect()
    }

    /// The background around the signs, a little larger than they are.
    pub fn paint_outline(&self, t: &Tokens, window: &mut Window, cx: &mut gpui::App) {
        const D: f32 = OUTLINE * std::f32::consts::FRAC_1_SQRT_2;
        let (far, ground) = (OUTLINE, t.map_background);
        let sides = [(far, 0.0), (-far, 0.0), (0.0, far), (0.0, -far)];
        for off in sides
            .into_iter()
            .chain([(D, D), (D, -D), (-D, D), (-D, -D)])
        {
            for (part, at) in self.placed(off) {
                match part {
                    Part::Sign(sign) => icon(sign.picture(), at, ground, window, cx),
                    Part::Count([_, count]) => paint_count(count, at, window, cx),
                    Part::Face(_) => {}
                }
            }
        }
    }

    pub fn paint_signs(&self, t: &Tokens, window: &mut Window, cx: &mut gpui::App) {
        for (part, at) in self.placed((0.0, 0.0)) {
            match part {
                Part::Sign(sign) => icon(sign.picture(), at, sign.ink(t), window, cx),
                Part::Face(Some(face)) => {
                    let round = Corners::all(gpui::px(FACE / 2.0));
                    let _ = window.paint_image(at, at, round, face.clone(), 0, false);
                }
                Part::Face(None) => icon(own::PILOT, at, t.text_secondary, window, cx),
                Part::Count([count, _]) => paint_count(count, at, window, cx),
            }
        }
    }
}

fn paint_count(count: &ShapedLine, at: Bounds<Pixels>, window: &mut Window, cx: &mut gpui::App) {
    let left = gpui::TextAlign::Left;
    let _ = count.paint(at.origin, at.size.height, left, None, window, cx);
}

enum Part<'a> {
    Face(&'a Face),
    Sign(Sign),
    Count(&'a [ShapedLine; 2]),
}

/// The edge of a region's plate: louder than a popup's on black.
pub(super) fn edge(t: &Tokens) -> Rgb {
    t.map_background.mix(t.map_system, 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOMES: Sign = Sign::Own(Own::Home);
    const CLONES: Sign = Sign::Own(Own::Clone);

    #[test]
    fn those_close_together_are_one_with_a_count() {
        let there = [
            (4, (0.0, 0.0), vec![(CLONES, 2)]),
            (5, (10.0, 0.0), vec![(HOMES, 1), (CLONES, 1)]),
            (6, (20.0, 0.0), vec![(Sign::Characters, 3)]),
            (7, (200.0, 0.0), vec![(CLONES, 1)]),
            (8, (201.0, 0.0), vec![]),
        ];
        let all = groups(&there, 40.0);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].nodes[0], 5, "the one in the middle");
        assert_eq!(
            all[0].signs,
            [(HOMES, 1), (Sign::Characters, 3), (CLONES, 3)]
        );
        assert_eq!(
            (&all[1].nodes[..], &all[1].signs[..]),
            (&[7][..], &[(CLONES, 1)][..])
        );
        // Each on its own when none are merged.
        assert_eq!(groups(&there, 0.0).len(), 4);
        // Wherever the map was dragged to.
        let moved = there
            .clone()
            .map(|(n, (x, y), s)| (n, (x + 333.0, y - 70.0), s));
        let nodes = |groups: Vec<Group>| groups.into_iter().map(|g| g.nodes).collect::<Vec<_>>();
        assert_eq!(nodes(groups(&moved, 40.0)), nodes(all));
    }

    #[test]
    fn assets_are_last() {
        let assets = Sign::Own(Own::Assets);
        let there = [
            (1, (0.0, 0.0), vec![(assets, 1)]),
            (2, (90.0, 0.0), vec![(assets, 1)]),
            (3, (100.0, 0.0), vec![(assets, 1), (CLONES, 1)]),
        ];
        let all = groups(&there, 40.0);
        assert_eq!(all[0].signs, [(CLONES, 1), (assets, 2)]);
        assert_eq!((all[1].is_assets(), &all[1].nodes[..]), (true, &[1][..]));
        assert!(!all[0].is_assets() && all.len() == 2);
    }

    #[test]
    fn plates_and_their_lines_keep_off_rings() {
        let (none, at) = (Taken::default(), (100.0, 100.0));
        let put = |rings: &[Ring]| {
            let way = InTheWay {
                taken: &none,
                rings,
                dots: None,
                gates: &none,
            };
            let area = place(at, 2.0, (50.0, 16.0), &way);
            let (from, to) = line_to(at, 2.0, area);
            let free =
                |ring: &Ring| !meets(ring, area) && (ring.0 == at || !crosses(ring, from, to));
            (area, rings.iter().all(free))
        };
        let (usual, _) = put(&[]);
        assert!(usual.0 .0 > at.0, "right of it");
        // One in the way of the plate, one of the line alone, its own.
        let rings = [((140.0, 100.0), 9.0), ((100.0, 116.0), 9.0), (at, 9.0)];
        for n in 1..=rings.len() {
            let (area, free) = put(&rings[..n]);
            assert!(free && area != usual, "{n}");
        }
    }

    #[test]
    fn plates_keep_off_names_if_they_can() {
        let mut taken = Taken::default();
        taken.add(((105.0, 80.0), (300.0, 120.0)));
        let put = |taken: &Taken| {
            let way = InTheWay {
                taken,
                rings: &[],
                dots: None,
                gates: &Taken::default(),
            };
            place((100.0, 100.0), 2.0, (50.0, 16.0), &way)
        };
        assert!(taken.is_free(put(&taken)));
        // Off a gate as well, if there's room near.
        let mut gates = Taken::default();
        gates.add(((100.0, 60.0), (103.0, 140.0)));
        let (none, at) = (Taken::default(), (100.0, 100.0));
        let way = InTheWay {
            taken: &none,
            rings: &[],
            dots: None,
            gates: &gates,
        };
        assert!(gates.is_free(place(at, 2.0, (14.0, 16.0), &way)));
        // There all the same.
        taken.add(((-900.0, -900.0), (900.0, 900.0)));
        let area = put(&taken);
        assert_eq!(area.1 .0 - area.0 .0, 50.0);
    }
}
