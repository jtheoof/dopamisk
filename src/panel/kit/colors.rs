//! A choice of colours (docs/design.md, Colour choice): squares to pick from,
//! one tab stop with the arrows, as the radio buttons are. What it's beside
//! has a field for any other colour.

use std::rc::Rc;

use gpui::{div, prelude::*, App, Axis, Div, IntoElement, RenderOnce, SharedString, Window};

use super::frame::{self, Cut, KeyPress};
use super::layout::Tip as _;
use crate::panel::theme::{color, size, tokens};
use crate::panel::tokens::{Rgb, Tokens};

/// A colour in a square, not to be picked.
pub fn swatch(ink: Rgb, t: &Tokens) -> Div {
    div()
        .flex_none()
        .size(size::CHECKBOX)
        .bg(color(ink))
        .border(size::LINE)
        .border_color(color(t.checkbox_border))
}

/// The four of a theme, side by side as in EVE.
pub fn swatches(all: [Rgb; 4], t: &Tokens) -> Div {
    let all = all.map(|ink| swatch(ink, t));
    div().flex().flex_none().gap(size::S2).children(all)
}

type OnSelect = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Colors {
    id: SharedString,
    options: Vec<(SharedString, Rgb)>,
    selected: Option<usize>,
    disabled: bool,
    on_select: Option<OnSelect>,
}

impl Colors {
    /// Each colour with its name, in Title Case.
    pub fn new(
        id: impl Into<SharedString>,
        options: impl IntoIterator<Item = (impl Into<SharedString>, Rgb)>,
    ) -> Self {
        Colors {
            id: id.into(),
            options: options.into_iter().map(|(n, c)| (n.into(), c)).collect(),
            selected: None,
            disabled: false,
            on_select: None,
        }
    }

    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.selected = index;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the index of the colour picked.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Colors {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let disabled = self.disabled;
        let count = self.options.len();
        let mut group = gpui_base::RadioGroup::new(self.id.clone())
            .axis(Axis::Horizontal)
            .flex()
            .flex_row()
            .flex_wrap()
            .ml(-size::S4);
        for (i, (name, ink)) in self.options.into_iter().enumerate() {
            let id = (self.id.clone(), i);
            let focus = window
                .use_keyed_state(
                    gpui::ElementId::NamedInteger(format!("{}-focus", self.id).into(), i as u64),
                    cx,
                    |_, cx| cx.focus_handle(),
                )
                .read(cx)
                .clone();
            let ring = frame::shows_ring(&focus, window);
            let keys = KeyPress::new(&id.clone().into(), &focus, window, cx);
            let checked = self.selected == Some(i);
            let on_select = self.on_select.clone();
            let square = div()
                .size(size::CHECKBOX)
                .bg(color(ink))
                .border(size::LINE)
                .border_color(color(t.checkbox_border));
            // The one chosen has a frame, clear of the colour.
            let framed = div()
                .p(size::S2)
                .border(size::LINE)
                .border_color(match checked {
                    true => color(t.text_strong),
                    false => gpui::transparent_black(),
                })
                .child(square);
            group = group.child(
                gpui_base::Radio::new(id)
                    .track_focus(&focus)
                    .set_position(i + 1, count)
                    .checked(checked)
                    .disabled(disabled)
                    .accessibility_label(name.clone())
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(size::CHECK_ROW)
                    .when(disabled, |r| r.opacity(FADED))
                    .when(!disabled, |r| {
                        keys.listen(
                            r.cursor_pointer()
                                .hover(|s| s.bg(color(t.hover)))
                                .active(|s| s.bg(color(t.pressed))),
                        )
                        .when(keys.down, |r| r.bg(color(t.pressed)))
                    })
                    .when(ring, |r| {
                        r.child(frame::focus_ring(Cut::None, color(t.border_primary)))
                    })
                    .when_some(on_select, |r, f| {
                        r.on_change(move |on, _, w, cx| {
                            if on {
                                f(i, w, cx)
                            }
                        })
                    })
                    .child(framed)
                    .tip(name),
            );
        }
        group
    }
}

/// How much of the colours is left while they can't be chosen.
const FADED: f32 = 0.35;
