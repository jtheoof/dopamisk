//! Radio buttons (docs/design.md, Radio button), for two to four
//! choices: a 16 px black circle with a grey ring, a 6 px `primary` dot
//! when selected, on 28 px rows. Hover and focus as the checkbox's;
//! disabled as the checkbox's too. One tab stop for the group; the arrows
//! move and select, as gpui-base's radio group does.

use std::rc::Rc;

use gpui::{div, prelude::*, App, Axis, IntoElement, RenderOnce, SharedString, Window};

use super::frame::{self, Cut, KeyPress};
use crate::panel::theme::{color, size, text, tokens};

type OnSelect = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Radios {
    id: SharedString,
    options: Vec<SharedString>,
    selected: Option<usize>,
    disabled: bool,
    vertical: bool,
    on_select: Option<OnSelect>,
}

impl Radios {
    /// Choices in a row; `options` in Title Case.
    pub fn new(
        id: impl Into<SharedString>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        Radios {
            id: id.into(),
            options: options.into_iter().map(Into::into).collect(),
            selected: None,
            disabled: false,
            vertical: false,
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

    /// One choice per line.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// Called with the index of the choice picked.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Radios {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let disabled = self.disabled;
        let count = self.options.len();
        let mut group = gpui_base::RadioGroup::new(self.id.clone())
            .axis(if self.vertical {
                Axis::Vertical
            } else {
                Axis::Horizontal
            })
            .flex()
            .when(self.vertical, |g| g.flex_col().items_start())
            .when(!self.vertical, |g| g.flex_row().flex_wrap().gap(size::S8));
        for (i, label) in self.options.into_iter().enumerate() {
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
            group = group.child(
                gpui_base::Radio::new(id)
                    .track_focus(&focus)
                    .set_position(i + 1, count)
                    .checked(checked)
                    .disabled(disabled)
                    .accessibility_label(label.clone())
                    .relative()
                    .flex()
                    .items_center()
                    .gap(size::S8)
                    .h(size::CHECK_ROW)
                    .px(size::S4)
                    .when(i == 0 || self.vertical, |r| r.ml(-size::S4))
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
                    .child(
                        div()
                            .flex_none()
                            .size(size::CHECKBOX)
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(color(t.checkbox_fill))
                            .border_1()
                            .border_color(color(t.checkbox_border))
                            .when(checked, |d| {
                                d.child(div().size(size::RADIO_DOT).rounded_full().bg(color(
                                    if disabled {
                                        t.primary_disabled
                                    } else {
                                        t.primary
                                    },
                                )))
                            }),
                    )
                    .child(
                        div()
                            .text_size(text::BODY)
                            .text_color(color(if disabled {
                                t.text_disabled_label
                            } else {
                                t.text
                            }))
                            .child(label),
                    ),
            );
        }
        group
    }
}
