//! The outlined frame of buttons, fields and dropdowns: a faint fill, a
//! 1 px border, and a bottom corner cut at 45° (docs/design.md, Button
//! and Dropdown). gpui's boxes can't cut a corner, so it's painted. Also
//! the keyboard focus ring every control shares.

use gpui::{
    canvas, fill, point, Bounds, FocusHandle, Hsla, IntoElement, PathBuilder, Pixels, Styled,
    Window,
};

use crate::panel::theme::size;

/// Which bottom corners of a frame are cut. A lone control has its
/// bottom-right cut; in a row of buttons only the outer ones are, the
/// first's bottom-left and the last's bottom-right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cut {
    #[default]
    BottomRight,
    BottomLeft,
    Both,
    None,
}

impl Cut {
    fn left(self) -> bool {
        matches!(self, Cut::BottomLeft | Cut::Both)
    }

    fn right(self) -> bool {
        matches!(self, Cut::BottomRight | Cut::Both)
    }
}

/// Paint a frame in `bounds`.
pub fn paint(
    bounds: Bounds<Pixels>,
    cut: Cut,
    inside: Option<Hsla>,
    border: Hsla,
    window: &mut Window,
) {
    let one = size::LINE;
    let (cl, cr) = (
        if cut.left() { size::CUT } else { Pixels::ZERO },
        if cut.right() { size::CUT } else { Pixels::ZERO },
    );
    let (l, t) = (bounds.origin.x, bounds.origin.y);
    let (r, b) = (l + bounds.size.width, t + bounds.size.height);
    if let Some(inside) = inside {
        let mut p = PathBuilder::fill();
        p.move_to(point(l, t));
        p.line_to(point(r, t));
        p.line_to(point(r, b - cr));
        p.line_to(point(r - cr, b));
        p.line_to(point(l + cl, b));
        p.line_to(point(l, b - cl));
        p.close();
        if let Ok(path) = p.build() {
            window.paint_path(path, inside);
        }
    }
    // Straight edges as quads, so they stay crisp.
    let edge = |a, z| fill(Bounds::from_corners(a, z), border);
    window.paint_quad(edge(point(l, t), point(r, t + one)));
    window.paint_quad(edge(point(l, t), point(l + one, b - cl)));
    window.paint_quad(edge(point(r - one, t), point(r, b - cr)));
    window.paint_quad(edge(point(l + cl, b - one), point(r - cr, b)));
    let mut diagonal = |from, to| {
        let mut d = PathBuilder::stroke(one);
        d.move_to(from);
        d.line_to(to);
        if let Ok(path) = d.build() {
            window.paint_path(path, border);
        }
    };
    if cut.right() {
        diagonal(point(r - one / 2., b - cr), point(r - cr, b - one / 2.));
    }
    if cut.left() {
        diagonal(point(l + one / 2., b - cl), point(l + cl, b - one / 2.));
    }
}

/// A frame behind a control's content: put it first among the children
/// of a `.relative()` element. `hover` replaces `inside` while the pointer
/// is over it. The element needs both a hover style and an id: gpui only
/// repaints on a hover change for an element that has the two, and
/// without them the fill changes late, when something else repaints.
pub fn backdrop(
    cut: Cut,
    inside: Option<Hsla>,
    hover: Option<Hsla>,
    border: Hsla,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let hovered = bounds.contains(&window.mouse_position());
            let inside = if hovered { hover.or(inside) } else { inside };
            paint(bounds, cut, inside, border, window);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Whether `focus` shows its ring: focused from the keyboard, in the
/// focused window (an inactive window shows none).
pub fn shows_ring(focus: &FocusHandle, window: &Window) -> bool {
    focus.is_focused(window) && window.last_input_was_keyboard() && window.is_window_active()
}

/// The keyboard focus ring of every control: the control's shape, 1 px
/// in `border-primary`, [`size::RING_OFFSET`] outside it, over the
/// layout (it never moves anything). Put it among the children of a
/// `.relative()` element.
pub fn focus_ring(cut: Cut, color: Hsla) -> impl IntoElement {
    let out = -size::RING_OFFSET;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| paint(bounds, cut, None, color, window),
    )
    .absolute()
    .top(out)
    .left(out)
    .right(out)
    .bottom(out)
}

/// The focus ring of a control drawn inside another's frame (the `×`
/// in a key recorder): inside its own bounds, so it doesn't run over
/// the outer frame.
pub fn inner_focus_ring(color: Hsla) -> impl IntoElement {
    let inset = size::S4;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| paint(bounds, Cut::None, None, color, window),
    )
    .absolute()
    .top(inset)
    .left(inset)
    .right(inset)
    .bottom(inset)
}
