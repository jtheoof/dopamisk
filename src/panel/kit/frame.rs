//! The outlined frame of buttons, fields and dropdowns: a faint fill, a
//! 1 px border, and a bottom corner cut at 45° (docs/design.md, Button
//! and Dropdown). gpui's boxes can't cut a corner, so it's painted. Also
//! the keyboard focus ring every control shares.

use std::sync::Arc;

use gpui::{
    canvas, div, fill, point, prelude::*, App, Bounds, ClickEvent, Context, ElementId, Entity,
    FocusHandle, HitboxBehavior, Hsla, IntoElement, KeyDownEvent, MouseButton, PathBuilder, Pixels,
    RenderOnce, Window,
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
///
/// `pressed` replaces both from the moment the mouse button goes down on
/// the control until it's released, wherever that is: the control answers
/// at once, though it acts on release.
pub fn backdrop(
    cut: Cut,
    inside: Option<Hsla>,
    hover: Option<Hsla>,
    pressed: Option<Hsla>,
    border: Hsla,
) -> Backdrop {
    Backdrop {
        cut,
        inside,
        hover,
        pressed,
        held: false,
        border,
    }
}

/// A band of `light` that passes over a frame from left to right, inside its
/// border and its cut corners: `far` along, from 0 to 1. After the
/// [`backdrop`], under what's written.
pub fn sweep(cut: Cut, far: f32, light: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            // Fast at first, from before the left edge to past the right one.
            let far = 1. - (1. - far).powi(3);
            let one = size::LINE;
            let (left, right) = (bounds.left() + one, bounds.right() - one);
            let half = bounds.size.width * SWEEP_HALF;
            let middle = left - half + (bounds.size.width + half * 2.) * far;
            let mut x = left.max((middle - half).round());
            while x < right.min(middle + half) {
                let off = f32::from((x - middle).abs()) / f32::from(half);
                // Where a corner is cut there's less of it.
                let corner = |is_cut: bool, from: Pixels| match is_cut {
                    true => (size::CUT - from).max(Pixels::ZERO),
                    false => Pixels::ZERO,
                };
                let less = corner(cut.left(), x - bounds.left())
                    .max(corner(cut.right(), bounds.right() - x - one));
                let strip = Bounds::from_corners(
                    point(x, bounds.top() + one),
                    point(x + one, bounds.bottom() - one - less),
                );
                window.paint_quad(fill(strip, light.opacity((1. - off).max(0.))));
                x += one;
            }
        },
    )
    .absolute()
    .inset_0()
}

/// Half of the band's width, of the frame's.
const SWEEP_HALF: f32 = 0.2;

/// See [`backdrop`].
#[derive(IntoElement)]
pub struct Backdrop {
    cut: Cut,
    inside: Option<Hsla>,
    hover: Option<Hsla>,
    pressed: Option<Hsla>,
    held: bool,
    border: Hsla,
}

impl Backdrop {
    /// Pressed from the keyboard (see [`KeyPress`]), which only the
    /// control's focused element hears.
    pub fn held(mut self, held: bool) -> Self {
        self.held = held;
        self
    }
}

impl RenderOnce for Backdrop {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Backdrop {
            cut,
            inside,
            hover,
            pressed,
            held: by_key,
            border,
        } = self;
        // Held down? Kept under the control's id. Not gpui's `active`
        // style: a focusable part of the control (a dropdown's value)
        // takes the press before a frame around it hears of it.
        let held = window.use_keyed_state("held", cx, |_, _| false);
        let fill = pressed.filter(|_| by_key || *held.read(cx));
        let to = move |on: bool| {
            let held = held.clone();
            move |cx: &mut App| held.update(cx, |held, cx| set(held, on, cx))
        };
        let (down, up, up_out) = (to(true), to(false), to(false));
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .when(pressed.is_some(), |d| {
                d.capture_any_mouse_down(move |ev, _, cx| {
                    if ev.button == MouseButton::Left {
                        down(cx)
                    }
                })
            })
            .capture_any_mouse_up(move |_, _, cx| up(cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(cx))
            .child(
                canvas(
                    // To know whether the pointer is on the control, and
                    // not on a menu or a popup over it.
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        // gpui keeps the pointer's last place once it left.
                        // On it, and nothing that takes the mouse over
                        // it: not `is_hovered`, false after any key, as
                        // the fill stays while one types in a field.
                        let hovered =
                            window.is_window_hovered() && hitbox.should_handle_scroll(window);
                        let rest = if hovered { hover.or(inside) } else { inside };
                        paint(bounds, cut, fill.or(rest), border, window);
                    },
                )
                .size_full(),
            )
    }
}

/// Enter or Space held down on a control: it acts when the key comes
/// back up, as with the mouse, and shows `pressed` until then.
pub struct KeyPress {
    held: Entity<bool>,
    /// Held down now.
    pub down: bool,
}

impl KeyPress {
    /// Of the control `id`, with `focus`.
    pub fn new(id: &ElementId, focus: &FocusHandle, window: &mut Window, cx: &mut App) -> Self {
        let id = ElementId::NamedChild(Arc::new(id.clone()), "key-held".into());
        let held = window.use_keyed_state(id, cx, |_, _| false);
        // The key may come up elsewhere once focus has moved.
        let down = *held.read(cx) && focus.is_focused(window) && window.is_window_active();
        KeyPress { held, down }
    }

    /// Listen on `element`, the one that takes the focus.
    pub fn listen<E: InteractiveElement>(&self, element: E) -> E {
        let (down, up) = (self.held.clone(), self.held.clone());
        element
            .capture_key_down(move |ev, _, cx| {
                let on = is_press(ev);
                down.update(cx, |held, cx| set(held, on, cx));
            })
            .capture_key_up(move |_, _, cx| up.update(cx, |held, cx| set(held, false, cx)))
    }
}

fn set(held: &mut bool, on: bool, cx: &mut Context<bool>) {
    if *held != on {
        *held = on;
        cx.notify();
    }
}

/// Whether a key presses the control that has the focus.
pub fn is_press(ev: &KeyDownEvent) -> bool {
    matches!(ev.keystroke.key.as_str(), "enter" | "space") && !ev.keystroke.modifiers.modified()
}

/// Whether a key opens the menu of what has the focus.
pub fn is_menu(ev: &KeyDownEvent) -> bool {
    let keys = &ev.keystroke;
    keys.key == "menu" || (keys.key == "f10" && keys.modifiers.shift)
}

/// Whether a key follows the link that has the focus: once, however long
/// it's held.
pub fn follows(ev: &KeyDownEvent) -> bool {
    is_press(ev) && !ev.is_held
}

/// Whether a click follows a link: not the second of two, as the first may
/// have been on what was there before, nor the one gpui makes of a
/// key that `follows` has done already.
pub fn is_follow(ev: &ClickEvent) -> bool {
    matches!(ev, ClickEvent::Mouse(_)) && ev.click_count() < 2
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

/// The focus ring of what fills a window or lies in text: along its own
/// edge, with no room around it for [`focus_ring`].
pub fn edge_ring(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| paint(bounds, Cut::None, None, color, window),
    )
    .absolute()
    .inset_0()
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
