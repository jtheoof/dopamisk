//! How much there is of something (docs/design.md, Share): a ring round the
//! number, a short bar beside it, or the row itself as a bar.

use std::f32::consts::TAU;

use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, relative, Bounds, Div,
    Hsla, PathBuilder, Pixels, Window,
};

use crate::panel::theme::{color, size};
use crate::panel::tokens::Tokens;

/// How strong the end of a row's bar is, and the line it ends with.
const END: f32 = 0.22;
const EDGE: f32 = 0.7;
/// What isn't there, of a ring or a bar.
const TRACK: f32 = 0.12;

/// Draw parts (each 0 to 1) of a ring in `bounds`, one after another,
/// clockwise from the top.
pub fn paint_ring(
    parts: &[(f32, Hsla)],
    track: Hsla,
    wide: Pixels,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let (middle, r) = (bounds.center(), (bounds.size.width - wide) / 2.);
    let at = |turn: f32| {
        let angle = turn * TAU;
        point(middle.x + r * angle.sin(), middle.y - r * angle.cos())
    };
    let mut arc = |from: f32, to: f32, ink: Hsla| {
        let mut path = PathBuilder::stroke(wide);
        path.move_to(at(from));
        // In two halves: one from a point to itself is none.
        for turn in [(from + to) / 2., to] {
            path.arc_to(point(r, r), Pixels::ZERO, false, true, at(turn));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, ink);
        }
    };
    arc(0., 1., track);
    let mut from = 0.;
    for &(share, ink) in parts {
        let to = (from + share).min(1.);
        if to > from {
            arc(from, to, ink);
            from = to;
        }
    }
}

/// A ring around what's put in it.
pub fn ring(parts: Vec<(f32, Hsla)>, t: Tokens) -> Div {
    ring_of(size::RING, size::RING_WIDE, parts, t)
}

/// The same in a line of numbers.
pub fn small_ring(parts: Vec<(f32, Hsla)>, t: Tokens) -> Div {
    ring_of(size::SMALL_RING, size::SMALL_RING_WIDE, parts, t)
}

fn ring_of(side: Pixels, wide: Pixels, parts: Vec<(f32, Hsla)>, t: Tokens) -> Div {
    let track = color(t.text_strong).opacity(TRACK);
    let drawn = canvas(
        |_, _, _| {},
        move |b, _, window, _| paint_ring(&parts, track, wide, b, window),
    );
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .justify_center()
        .size(side)
        .child(drawn.absolute().inset_0())
}

/// A bar that takes the room there is.
pub fn meter(share: f32, ink: Hsla, t: Tokens) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .h(size::METER)
        .bg(color(t.text_strong).opacity(TRACK))
        .child(div().h_full().w(relative(share.clamp(0., 1.))).bg(ink))
}

/// The same, no more than a line.
pub fn thin_meter(share: f32, ink: Hsla, t: Tokens) -> Div {
    meter(share, ink, t).h(size::S2)
}

/// Behind a row's cells: it's stronger towards its end, and so never looks
/// like a row that's lit up.
pub(super) fn row_bar(share: f32, t: Tokens) -> Div {
    let ink = color(t.primary);
    let there = share > 0.;
    // Only above and below: the row's numbers may be right where it ends.
    let mark = || {
        div()
            .absolute()
            .right_0()
            .w(size::S2)
            .h(size::ROW_BAR_MARK)
            .bg(ink.opacity(EDGE))
    };
    div()
        .absolute()
        .left_0()
        .top(size::LINE)
        .bottom(size::LINE)
        .w(relative(share.clamp(0., 1.)))
        .when(there, |d| {
            d.bg(linear_gradient(
                90.,
                linear_color_stop(ink.opacity(0.), 0.),
                linear_color_stop(ink.opacity(END), 1.),
            ))
            .child(mark().top_0())
            .child(mark().bottom_0())
        })
}
