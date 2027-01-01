//! Where the danger is, on the card of an alert about intel: the way from
//! the nearest of my characters to its system, on the title's line, drawn
//! as the map draws it (docs/design.md, Notification). It reads from me to
//! the danger: the character's portrait, a dot for each system on the way,
//! and the system's intel ring. Long ways don't grow: past `ALL` jumps the
//! middle folds into how many jumps it hides.

use std::ops::Range;
use std::sync::Arc;

use gpui::{div, img, prelude::*, px, AnyElement, Div, Hsla, RenderImage, SharedString};
use gpui_component::Icon;

use crate::clock::ago;
use crate::eve_data;
use crate::intel::positions;
use crate::intel::state::Known;
use crate::map::colors::{age_color, CONTESTED};
use crate::map::intel::{Age, Intel};
use crate::notifications::Nearest;
use crate::panel::kit::{icons, Tip as _};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens};
use crate::standings::Standings;

/// Every system is a dot up to this many jumps.
pub const ALL: usize = 6;
/// The dots kept at each end of a way that's folded.
const ENDS: usize = 2;
/// The farthest a way is looked for.
const FARTHEST: u32 = 100;
/// A system's dot, and the map's intel ring around it.
const DOT: f32 = 6.;
const RING: f32 = 16.;
/// A portrait, and the ring of my characters around it.
pub const FACE: f32 = 16.;
const FACE_RING: f32 = 20.;
/// The same, in the ring of the system it's about.
const HERE: f32 = 24.;
/// A gate, and what's between it and a system.
const GATE: f32 = 8.;
const GATE_WIDTH: f32 = 1.5;
const AIR: f32 = 2.;
/// About as wide as a digit of the fold's number, and a little more.
const DIGIT: f32 = 9.;

/// The way to what a card is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Way {
    /// From the nearest's system to the card's.
    pub route: Vec<usize>,
    pub nearest: Nearest,
}

/// What a system on the way shows of its intel, as on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Its age, whether a hostile may still be there, and when it was
    /// last said.
    Intel(Age, bool, i64),
    /// Since then.
    Clear(i64),
    /// Only friends: no ring, which asks to look out.
    Friends,
    /// Nobody was reported, but its hub is fought over or will be.
    Contested,
}

/// What a system shows that was seen to be clear `at`, unless something was
/// said of it since.
pub fn cleared(mark: Option<Mark>, at: i64) -> Mark {
    match mark {
        Some(said @ (Mark::Intel(.., time) | Mark::Clear(time))) if time > at => said,
        _ => Mark::Clear(at),
    }
}

impl Way {
    /// The way from `nearest` to `to` through gates, if there's one.
    pub fn new(nearest: &Nearest, to: usize) -> Option<Way> {
        let route = eve_data::universe().route(nearest.system, to, FARTHEST)?;
        Some(Way {
            route,
            nearest: nearest.clone(),
        })
    }

    pub fn jumps(&self) -> usize {
        self.route.len().saturating_sub(1)
    }

    /// What it leads to.
    pub fn end(&self) -> usize {
        self.route[self.route.len() - 1]
    }

    /// How far, in short, at the right of the title: "4 jumps". In the
    /// same system it's who's there.
    pub fn short(&self) -> Option<String> {
        match self.jumps() {
            0 if self.nearest.character => Some(format!("In {}'s system", self.nearest.name)),
            0 => None,
            1 => Some("1 jump".to_string()),
            n => Some(format!("{n} jumps")),
        }
    }

    /// The same, with from where, for the end's tooltip.
    fn said(&self) -> String {
        let name = &self.nearest.name;
        match self.jumps() {
            0 if self.nearest.character => format!("In {name}'s system"),
            0 => name.clone(),
            1 => format!("1 jump from {name}"),
            n => format!("{n} jumps from {name}"),
        }
    }

    /// What each system on the way shows now.
    pub fn marks(&self, known: &Known, who: &Standings, now: i64) -> Vec<Option<Mark>> {
        let (data, types) = (eve_data::universe(), eve_data::types());
        let mark = |system: &usize| {
            let found = known.get(system).filter(|f| !f.is_empty())?;
            let intel = Intel::new(found, data, types, who);
            Some(match () {
                _ if intel.clear => Mark::Clear(intel.time),
                _ if intel.only_friends => Mark::Friends,
                _ => Mark::Intel(intel.age(now), intel.is_fresh(now), intel.time),
            })
        };
        self.route.iter().map(mark).collect()
    }
}

/// What's drawn of a way, from the nearest to the card's system.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Nearest,
    /// A system on the way, by its place on it.
    Dot(usize),
    /// Those left out.
    Fold(Range<usize>),
    End,
}

/// The pieces of a way through so many systems, with `ends` dots kept at
/// each end of its middle if it's folded.
fn pieces(systems: usize, ends: Option<usize>) -> Vec<Piece> {
    if systems <= 1 {
        return vec![Piece::End];
    }
    let middle = 1..systems - 1;
    let mut pieces = vec![Piece::Nearest];
    // A fold hides two at least: one is as wide as its number.
    match ends.filter(|&ends| middle.len() > ends * 2 + 1) {
        None => pieces.extend(middle.map(Piece::Dot)),
        Some(ends) => {
            let fold = middle.start + ends..middle.end - ends;
            pieces.extend((middle.start..fold.start).map(Piece::Dot));
            pieces.push(Piece::Fold(fold.clone()));
            pieces.extend((fold.end..middle.end).map(Piece::Dot));
        }
    }
    pieces.push(Piece::End);
    pieces
}

/// The ways to draw it, the one that says the most first: every system up
/// to `ALL` jumps, then fewer and fewer dots by the fold.
fn layouts(systems: usize) -> Vec<Vec<Piece>> {
    let whole = (systems <= ALL + 1).then(|| pieces(systems, None));
    let folded = (0..=ENDS).rev().map(|ends| pieces(systems, Some(ends)));
    let mut layouts: Vec<Vec<Piece>> = whole.into_iter().chain(folded).collect();
    layouts.dedup();
    layouts
}

fn spot(side: f32) -> Div {
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
}

fn disc(side: f32, ink: Hsla) -> Div {
    div().absolute().size(px(side)).rounded_full().bg(ink)
}

fn ring(side: f32, width: f32, ink: Hsla) -> Div {
    div()
        .absolute()
        .size(px(side))
        .rounded_full()
        .border(px(width))
        .border_color(ink)
}

struct Inks {
    quiet: Hsla,
    gate: Hsla,
    positive: Rgb,
}

impl Inks {
    /// A mark's ring: its colour and width, as on the map.
    fn ring(&self, mark: Option<Mark>) -> Option<(Rgb, f32)> {
        match mark? {
            Mark::Intel(age, fresh, _) => Some((Rgb(age_color(age)), if fresh { 2. } else { 1. })),
            Mark::Clear(_) => Some((self.positive, 1.)),
            Mark::Friends => None,
            Mark::Contested => Some((Rgb(CONTESTED), 2.)),
        }
    }

    /// A system's dot, in a ring with its glow if there's intel.
    fn dot(&self, mark: Option<Mark>) -> Div {
        match self.ring(mark) {
            None => spot(DOT).child(disc(DOT, self.quiet)),
            Some((ink, width)) => spot(RING)
                .child(disc(RING, color(ink).opacity(0.35)))
                .child(disc(DOT, self.quiet))
                .child(ring(RING, width, color(ink))),
        }
    }

    /// How wide `pieces` are drawn, with what's on the way.
    fn width(&self, way: &Way, pieces: &[Piece], mark: impl Fn(usize) -> Option<Mark>) -> f32 {
        let ringed = |at: usize| self.ring(mark(at)).is_some();
        let one = |piece: &Piece| match piece {
            Piece::Nearest if !way.nearest.character => RING,
            Piece::Nearest if ringed(0) => HERE,
            Piece::Nearest => FACE_RING,
            Piece::End if way.route.len() == 1 && way.nearest.character => HERE,
            Piece::End => RING,
            Piece::Dot(at) if ringed(*at) => RING,
            Piece::Dot(_) => DOT,
            Piece::Fold(hidden) => {
                let ring = if hidden.clone().any(ringed) {
                    RING + AIR * 2.
                } else {
                    0.
                };
                ring + DIGIT * hidden.len().to_string().len() as f32
            }
        };
        let gates = pieces.len().saturating_sub(1) as f32 * (GATE + AIR * 2.);
        pieces.iter().map(one).sum::<f32>() + gates
    }

    fn gate(&self) -> Div {
        (div().flex_none().w(px(GATE)).h(px(GATE_WIDTH)))
            .mx(px(AIR))
            .bg(self.gate)
    }
}

/// A character's portrait in the ring of my characters, or a system's dot
/// in a quieter one.
fn nearest(nearest: &Nearest, face: Option<Arc<RenderImage>>, inks: &Inks, t: &Tokens) -> Div {
    if !nearest.character {
        return spot(RING).child(disc(DOT, inks.quiet)).child(ring(
            RING,
            f32::from(size::MAP_RING),
            color(t.text),
        ));
    }
    let inside = match face {
        Some(face) => img(face).size(px(FACE)).rounded_full().into_any_element(),
        None => Icon::new(icons::PILOT)
            .size(px(FACE - 2.))
            .text_color(color(t.text_secondary))
            .into_any_element(),
    };
    (spot(FACE_RING).child(inside)).child(ring(FACE_RING, 2., color(t.primary)))
}

/// The way, from the nearest to the card's system, in `room`
/// px: folded more if need be. `marks` is what each system on it shows
/// now; `face` the nearest's portrait.
pub fn strip(
    card: usize,
    way: &Way,
    marks: &[Option<Mark>],
    face: Option<Arc<RenderImage>>,
    room: f32,
    t: &Tokens,
) -> Div {
    let inks = Inks {
        quiet: color(t.map_system).opacity(0.6),
        gate: color(t.map_system).opacity(0.6 * 0.86),
        positive: t.positive,
    };
    let mark = |i: usize| marks.get(i).copied().flatten();
    let name = |i: usize| eve_data::universe().systems[way.route[i]].name.clone();
    let now = positions::now();
    // A system's name, and how old its intel is: colours alone don't say.
    let told = |i: usize| match mark(i) {
        None => name(i),
        Some(Mark::Intel(_, _, time)) => format!("{}, reported {} ago", name(i), ago(now - time)),
        Some(Mark::Clear(time)) => format!("{}, reported clear {} ago", name(i), ago(now - time)),
        Some(Mark::Friends) => format!("{}, only friends", name(i)),
        Some(Mark::Contested) => name(i),
    };
    let end = way.route.len() - 1;
    // What it's about has its ring, also when what was said there is gone
    // by now; none if they turned out to be friends, as on the map.
    let end_ring = match mark(end) {
        None => Some((Rgb(age_color(Age::New)), 2.)),
        mark => inks.ring(mark),
    };
    let mut layouts = layouts(way.route.len()).into_iter().peekable();
    let mut pieces = Vec::new();
    while let Some(next) = layouts.next() {
        let fits = inks.width(way, &next, mark) <= room;
        pieces = next;
        if fits || layouts.peek().is_none() {
            break;
        }
    }
    let last = pieces.len() - 1;
    let mut drawn: Vec<AnyElement> = Vec::new();
    for (i, piece) in pieces.into_iter().enumerate() {
        let (piece, tip) = match piece {
            // Intel where the character is: they're in its ring.
            Piece::Nearest => {
                let me = nearest(&way.nearest, face.clone(), &inks, t);
                let piece = match inks.ring(mark(0)).filter(|_| way.nearest.character) {
                    Some((ink, width)) => spot(HERE).child(me).child(ring(HERE, width, color(ink))),
                    None => me,
                };
                let tip = match mark(0) {
                    Some(_) => format!("{}; {}", way.said(), told(0)),
                    None => way.said(),
                };
                (piece, tip)
            }
            // Here: the portrait in the system's ring.
            Piece::End if end == 0 && way.nearest.character => {
                let me = nearest(&way.nearest, face.clone(), &inks, t);
                let piece = match end_ring {
                    Some((ink, width)) => spot(HERE).child(me).child(ring(HERE, width, color(ink))),
                    None => me,
                };
                (piece, format!("{}: {}", told(0), way.said()))
            }
            Piece::End => {
                let piece = match end_ring {
                    Some((ink, width)) => spot(RING)
                        .child(disc(RING, color(ink).opacity(0.35)))
                        .child(disc(DOT, inks.quiet))
                        .child(ring(RING, width, color(ink))),
                    None => inks.dot(None),
                };
                (piece, told(end))
            }
            Piece::Dot(at) => (inks.dot(mark(at)), told(at)),
            Piece::Fold(hidden) => {
                let n = hidden.len();
                // The worst there is in it: a threat between me and there.
                let worst = (hidden.clone())
                    .filter_map(|at| mark(at).filter(|m| inks.ring(Some(*m)).is_some()))
                    .min_by_key(|m| match m {
                        Mark::Intel(age, fresh, _) => (0, !fresh, *age),
                        _ => (1, true, Age::Old),
                    });
                // Apart, not to read as so many there.
                let piece = (div().flex().flex_none().items_center().gap(px(AIR * 2.)))
                    .children(worst.map(|m| inks.dot(Some(m))))
                    .child(
                        div()
                            .text_size(text::DETAIL)
                            .text_color(color(t.text_secondary))
                            .child(n.to_string()),
                    );
                (piece, format!("{n} more jumps"))
            }
        };
        let id = SharedString::from(format!("way-{card}-{i}"));
        drawn.push(piece.id(id).tip(tip).into_any_element());
        if i < last {
            drawn.push(inks.gate().into_any_element());
        }
    }
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(size::POPUP_ROW)
        .children(drawn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clear_system_isnt_red_until_more_is_said() {
        let intel = |time| Mark::Intel(Age::New, true, time);
        assert_eq!(cleared(None, 100), Mark::Clear(100));
        assert_eq!(cleared(Some(intel(90)), 100), Mark::Clear(100));
        assert_eq!(cleared(Some(intel(101)), 100), intel(101));
        assert_eq!(cleared(Some(Mark::Clear(120)), 100), Mark::Clear(120));
    }

    #[test]
    fn every_system_is_a_dot_up_to_six_jumps() {
        let first = |systems| layouts(systems).remove(0);
        assert_eq!(first(1), [Piece::End]);
        assert_eq!(first(2), [Piece::Nearest, Piece::End]);
        let six = first(ALL + 1);
        assert_eq!(six.len(), ALL + 1);
        assert!(!six.iter().any(|p| matches!(p, Piece::Fold(_))));
    }

    #[test]
    fn a_long_way_folds_its_middle() {
        // 12 jumps: the ends, two dots by each, and 7 jumps folded.
        let mut twelve = layouts(13).into_iter();
        assert_eq!(
            twelve.next().unwrap(),
            [
                Piece::Nearest,
                Piece::Dot(1),
                Piece::Dot(2),
                Piece::Fold(3..10),
                Piece::Dot(10),
                Piece::Dot(11),
                Piece::End,
            ]
        );
        // As long as six, folded or not.
        assert_eq!(layouts(80)[0].len(), 7);
        // Short of room, fewer dots by the fold.
        let one = [
            Piece::Nearest,
            Piece::Dot(1),
            Piece::Fold(2..11),
            Piece::Dot(11),
            Piece::End,
        ];
        assert_eq!(twelve.next().unwrap(), one);
        let none = [Piece::Nearest, Piece::Fold(1..12), Piece::End];
        assert_eq!(twelve.next().unwrap(), none);
        assert_eq!(twelve.next(), None);
        // A short way folds too, if it must.
        let four: Vec<usize> = layouts(5).iter().map(Vec::len).collect();
        assert_eq!(four, [5, 3]);
    }

    #[test]
    fn says_how_far_in_short() {
        let data = eve_data::universe();
        let home = data.find("HED-GP").unwrap();
        let ana = Nearest {
            name: "Ana Prime".into(),
            system: home,
            character: true,
        };
        let here = Way::new(&ana, home).unwrap();
        assert_eq!(here.short().as_deref(), Some("In Ana Prime's system"));
        let next = data.find("SV5-8N").unwrap();
        let way = Way::new(&ana, next).unwrap();
        assert_eq!(way.route, [home, next]);
        assert_eq!(way.short().as_deref(), Some("1 jump"));
        assert_eq!(way.said(), "1 jump from Ana Prime");
        let system = Nearest {
            character: false,
            name: "HED-GP".into(),
            ..ana
        };
        assert_eq!(Way::new(&system, home).unwrap().short(), None);
        // No gates to a wormhole.
        let wormhole = data.find("J105443").unwrap();
        assert_eq!(Way::new(&system, wormhole), None);
    }
}
