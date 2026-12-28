//! A line of words with names in it that lead somewhere, and one stop for the
//! keyboard for all the names of a row (docs/design.md, Notifications
//! window).

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, point, prelude::*, AnyElement, App, Bounds, ElementId, Hsla, IntoElement,
    KeyDownEvent, MouseButton, Pixels, Point, RenderOnce, Role, SharedString, Window,
};

use super::layout::{cut_off, Tip as _};
use super::{frame, NameLink};
use crate::panel::theme::{color, size, tokens};

/// How much sooner than what's before it a part is cut: the last goes first.
const CUT_FIRST: f32 = 10_000.;
/// Parts after so many are cut together: the numbers have an end.
const APART: i32 = 8;

type LinkOf<P> = dyn Fn(ElementId, &P, AnyElement) -> NameLink;

/// Text on one line, cut off at its end where there's no room, with links in
/// it. All of it is the tooltip then, as [`super::Truncated`]'s.
#[derive(IntoElement)]
pub struct NamedLine {
    id: ElementId,
    parts: Vec<(SharedString, Option<NameLink>)>,
    ink: Option<Hsla>,
}

impl NamedLine {
    /// `link` makes a link of a part that has a `P`, and of what's drawn for
    /// it.
    pub fn new<'a, P>(
        id: impl Into<ElementId>,
        parts: impl IntoIterator<Item = (&'a str, Option<P>)>,
        link: &LinkOf<P>,
    ) -> Self {
        let id = id.into();
        let part = |(i, (text, leads)): (usize, (&str, Option<P>))| {
            let text = SharedString::from(text.to_string());
            let link = leads.map(|leads| {
                let drawn = div().truncate().child(text.clone()).into_any_element();
                link((id.clone(), format!("name-{i}")).into(), &leads, drawn)
            });
            (text, link)
        };
        let parts = parts.into_iter().enumerate().map(part).collect();
        NamedLine {
            id,
            parts,
            ink: None,
        }
    }

    /// The names in this colour, not in that of the words around them.
    pub fn ink(mut self, ink: Hsla) -> Self {
        self.ink = Some(ink);
        self
    }
}

impl RenderOnce for NamedLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let cut = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        let is_cut = *cut.read(cx);
        let all: String = self.parts.iter().map(|(text, _)| text.as_ref()).collect();
        let all = SharedString::from(all);
        let (id, ink) = (self.id.clone(), self.ink);
        let parts = self.parts.into_iter().enumerate();
        let parts = parts.map(|(i, (text, link))| {
            let part = div()
                .min_w_0()
                .flex_shrink(CUT_FIRST.powi((i as i32).min(APART)));
            match link {
                Some(link) => part
                    .when_some(ink, |d, ink| d.text_color(ink))
                    .child(match is_cut {
                        true => link.also(all.clone()),
                        false => link,
                    })
                    .into_any_element(),
                None => part
                    .id((id.clone(), format!("text-{i}")))
                    .truncate()
                    .when(is_cut, |d| d.tip(all.clone()))
                    .child(text)
                    .into_any_element(),
            }
        });
        let parts: Vec<AnyElement> = parts.collect();
        div()
            .relative()
            .flex()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .children(parts)
            .child(cut_off(all, cut))
    }
}

type OnMenu = Rc<dyn Fn(Point<Pixels>, Option<Pixels>, &mut Window, &mut App)>;

/// Around what has names that are links for the mouse alone: one stop of the
/// keyboard for all of them. Enter, Space, the Menu key and Shift+F10 open
/// their menu under it.
#[derive(IntoElement)]
pub struct NameStop {
    id: ElementId,
    said: SharedString,
    on_menu: OnMenu,
    child: AnyElement,
}

impl NameStop {
    /// `said`: what a screen reader says. `menu` gets where to open it, and
    /// how high what it's under is.
    pub fn new(
        id: impl Into<ElementId>,
        said: impl Into<SharedString>,
        child: impl IntoElement,
        menu: impl Fn(Point<Pixels>, Option<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        NameStop {
            id: id.into(),
            said: said.into(),
            on_menu: Rc::new(menu),
            child: child.into_any_element(),
        }
    }
}

impl RenderOnce for NameStop {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone().tab_stop(true);
        let ring = frame::shows_ring(&focus, window);
        let (drawn, measure) = place(self.id.clone(), window, cx);
        let menu = self.on_menu;
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.said)
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                if frame::is_press(ev) || frame::is_menu(ev) {
                    cx.stop_propagation();
                    if !ev.is_held {
                        let at = drawn.get();
                        let under = at.bottom_left() + point(size::S24, Pixels::ZERO);
                        menu(under, Some(at.size.height), window, cx);
                    }
                }
            })
            .child(self.child)
            .child(measure)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
    }
}

/// Around a link that has a menu: a right click opens it there, the Menu key
/// and Shift+F10 under the link while that has the focus.
#[derive(IntoElement)]
pub struct MenuOn {
    id: ElementId,
    on_menu: OnMenu,
    child: AnyElement,
}

impl MenuOn {
    pub fn new(
        id: impl Into<ElementId>,
        child: impl IntoElement,
        menu: impl Fn(Point<Pixels>, Option<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        MenuOn {
            id: id.into(),
            on_menu: Rc::new(menu),
            child: child.into_any_element(),
        }
    }
}

impl RenderOnce for MenuOn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (drawn, measure) = place(self.id, window, cx);
        let (by_pointer, by_key) = (self.on_menu.clone(), self.on_menu);
        div()
            .relative()
            .min_w_0()
            .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                cx.stop_propagation();
                by_pointer(ev.position, None, window, cx);
            })
            .on_key_down(move |ev, window, cx| {
                if frame::is_menu(ev) {
                    cx.stop_propagation();
                    if !ev.is_held {
                        let at = drawn.get();
                        by_key(at.bottom_left(), Some(at.size.height), window, cx);
                    }
                }
            })
            .child(self.child)
            .child(measure)
    }
}

/// Where the element `id` was drawn, once this child of it is.
fn place(
    id: ElementId,
    window: &mut Window,
    cx: &mut App,
) -> (Rc<Cell<Bounds<Pixels>>>, impl IntoElement) {
    let drawn = window.use_keyed_state((id, "drawn"), cx, |_, _| {
        Rc::<Cell<Bounds<Pixels>>>::default()
    });
    let drawn = drawn.read(cx).clone();
    let measured = drawn.clone();
    let measure = canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {});
    (drawn, measure.absolute().inset_0())
}
