//! How much there is of something (docs/design.md, Share): a ring round the
//! number, a short bar beside it, one split in parts, or the row itself as a
//! bar.

use std::f32::consts::TAU;

use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, relative, Bounds, Div,
    Hsla, PathBuilder, Pixels, Window,
};

use super::table::ROW;
use crate::panel::theme::{color, size};
use crate::panel::tokens::Tokens;

/// How strong the line is that a row's bar ends with.
const EDGE: f32 = 0.7;
/// What isn't there, of a ring or a bar.
const TRACK: f32 = 0.12;

/// What keeps the parts of a ring apart, and the least there is of one.
const GAP: f32 = 2.;
const LEAST: f32 = 2.;

/// A part of a ring: 0 to 1 of it.
#[derive(Debug, Clone, Copy)]
pub struct Part {
    pub share: f32,
    pub ink: Hsla,
    /// What's gone: no more than a line.
    pub thin: bool,
}

/// Draw the parts of a ring in `bounds`, one after another, clockwise from
/// the top.
pub fn paint_ring(
    parts: &[Part],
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
    let mut arc = |from: f32, to: f32, wide: Pixels, ink: Hsla| {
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
    let there = || parts.iter().filter(|part| part.share > 0.);
    if there().map(|part| part.share).sum::<f32>() < 0.995 {
        arc(0., 1., wide, track);
    }
    let around = TAU * f32::from(r);
    let gap = match there().count() {
        0 | 1 => 0.,
        _ => GAP / around,
    };
    let mut from = 0.;
    for part in there() {
        let to = (from + part.share).min(1.);
        let end = (to - gap / 2.).max(from + gap / 2. + LEAST / around);
        let wide = match part.thin {
            true => wide * 0.4,
            false => wide,
        };
        arc(from + gap / 2., end, wide, part.ink);
        from = to;
    }
}

/// A ring around what's put in it.
pub fn ring(parts: Vec<Part>, t: Tokens) -> Div {
    ring_of(size::RING, size::RING_WIDE, parts, t)
}

/// The same in a line of numbers.
pub fn small_ring(parts: Vec<Part>, t: Tokens) -> Div {
    ring_of(size::SMALL_RING, size::SMALL_RING_WIDE, parts, t)
}

fn ring_of(side: Pixels, wide: Pixels, parts: Vec<Part>, t: Tokens) -> Div {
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

/// How the parts of something share it: side by side in a bar, each with its
/// share, from 0 to 1. What they are is in a tooltip.
pub fn split_bar(parts: impl IntoIterator<Item = (Hsla, f32)>) -> Div {
    let part = |(ink, share): (Hsla, f32)| {
        div()
            .h_full()
            .min_w(size::LINE)
            .flex_shrink(1.)
            .flex_basis(relative(share))
            .bg(ink)
    };
    div()
        .flex()
        .gap(size::LINE)
        .w(size::SPLIT_BAR)
        .h(size::SPLIT_BAR_H)
        .children(parts.into_iter().map(part))
}

/// Behind a row's cells: what's left, stronger towards its end, and so never
/// like a row that's lit up, and after it what the player's characters mined.
pub(super) fn row_bar([left, mine]: [f32; 2], selected: bool, t: Tokens) -> Div {
    let strong = if selected { 0. } else { Tokens::ROW_BAR };
    let left = left.clamp(0., 1.);
    let mine = mine.clamp(0., 1. - left);
    // Only above and below: the row's numbers may be right where it ends.
    let mark = |ink: Hsla| {
        div()
            .absolute()
            .right_0()
            .w(size::S2)
            .h(size::ROW_BAR_MARK)
            .bg(ink.opacity(EDGE))
    };
    let part = |from: f32, share: f32, ink: Hsla| {
        div()
            .absolute()
            .left(relative(from))
            .top(size::LINE)
            .bottom(size::LINE)
            .w(relative(share))
            .child(mark(ink).top_0())
            .child(mark(ink).bottom_0())
    };
    let (ink, own) = (color(t.primary), color(t.mine));
    let rising = move |end: f32| {
        let from = linear_color_stop(ink.opacity(0.), 0.);
        linear_gradient(90., from, linear_color_stop(ink.opacity(end), 1.))
    };
    // Only its end where the row is lit up, or its text couldn't be read.
    div()
        .absolute()
        .inset_0()
        .children((left > 0.).then(|| {
            let bar = part(0., left, ink).bg(rising(strong));
            bar.group_hover(ROW, move |s| s.bg(rising(0.)))
        }))
        .children((mine > 0.).then(|| {
            let bar = part(left, mine, own).bg(own.opacity(strong));
            bar.group_hover(ROW, move |s| s.bg(own.opacity(0.)))
        }))
}
