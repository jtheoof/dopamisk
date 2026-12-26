//! The mark of who commands a fleet, wing or squad, as the previews in the
//! game have it (`crate::text_render::chevrons`).

use gpui::{canvas, point, prelude::*, Bounds, IntoElement, PathBuilder, Pixels, Window};

use crate::fleet::Mark;
use crate::panel::theme::{color, size};
use crate::panel::tokens::Rgb;
use crate::text_render as drawn;

pub fn chevrons(mark: Mark) -> impl IntoElement {
    let count = mark.role.chevrons();
    let edge = color(Rgb::from(drawn::edge_of(mark.ink)));
    let ink = color(Rgb::from(mark.ink));
    let one = size::LINE;
    let wide = one * (drawn::CHEVRON_WIDE + 2. * drawn::CHEVRON_EDGE);
    let high = one
        * (drawn::CHEVRON_RISE
            + drawn::CHEVRON_THICK
            + 2. * drawn::CHEVRON_EDGE
            + drawn::CHEVRON_PITCH * (count - 1) as f32);
    let paint = move |room: Bounds<Pixels>, more: f32, ink, window: &mut Window| {
        let middle = room.center().x;
        let half = drawn::CHEVRON_WIDE / 2.;
        let slope = drawn::CHEVRON_RISE / half;
        for n in 0..count {
            let top = drawn::CHEVRON_EDGE + drawn::CHEVRON_PITCH * n as f32;
            let at = |x: f32, y: f32| point(middle + one * x, room.top() + one * y);
            let (out, ends) = (half + more, (half + more) * slope);
            let low = top + drawn::CHEVRON_THICK + more;
            let high = top - more;
            let mut path = PathBuilder::fill();
            path.move_to(at(0., high));
            path.line_to(at(out, high + ends));
            path.line_to(at(out, low + ends));
            path.line_to(at(0., low));
            path.line_to(at(-out, low + ends));
            path.line_to(at(-out, high + ends));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        }
    };
    canvas(
        |_, _, _| {},
        move |room, _, window, _| {
            // All the edges first: they aren't over another's colour.
            paint(room, drawn::CHEVRON_EDGE, edge, window);
            paint(room, 0., ink, window);
        },
    )
    .flex_none()
    .w(wide)
    .h(high)
}
