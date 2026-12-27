//! Radio buttons (docs/design.md, Radio button), for two to four
//! choices, or for the colour themes: a 16 px black circle with a grey
//! ring, a 6 px `primary` dot when selected, on 28 px rows. Hover and focus
//! as the checkbox's; disabled as the checkbox's too. One tab stop for the
//! group; the arrows move and select, as gpui-base's radio group does.

use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Axis, Div, IntoElement, RenderOnce, SharedString, Window,
};

use super::frame::{self, Cut, KeyPress};
use super::layout::{cut_off, Tip as _, Truncated};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::{Rgb, Tokens};

type OnSelect = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One of the choices, with what else is on its line.
struct Choice {
    label: SharedString,
    /// For a screen reader, if it's not the label.
    spoken: Option<SharedString>,
    heading: Option<SharedString>,
    help: Option<SharedString>,
    swatches: Option<[Rgb; 4]>,
    beside: Option<AnyElement>,
    under: Option<AnyElement>,
}

#[derive(IntoElement)]
pub struct Radios {
    id: SharedString,
    options: Vec<Choice>,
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
            options: (options.into_iter())
                .map(|label| Choice {
                    label: label.into(),
                    spoken: None,
                    heading: None,
                    help: None,
                    swatches: None,
                    beside: None,
                    under: None,
                })
                .collect(),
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

    /// A group's name over the choice at `index`, for one per line.
    pub fn heading(mut self, index: usize, name: impl Into<SharedString>) -> Self {
        self.options[index].heading = Some(name.into());
        self
    }

    /// A line on what the choice at `index` does, under it, for one per line.
    /// It stays one, so that another in its place moves nothing.
    pub fn help(mut self, index: usize, text: impl Into<SharedString>) -> Self {
        self.options[index].help = Some(text.into());
        self
    }

    /// The name of the choice at `index` for a screen reader, when what's
    /// beside it is a part of what it says.
    pub fn spoken(mut self, index: usize, name: impl Into<SharedString>) -> Self {
        self.options[index].spoken = Some(name.into());
        self
    }

    /// The colours of a theme before its name.
    pub fn swatches(mut self, index: usize, colours: [Rgb; 4]) -> Self {
        self.options[index].swatches = Some(colours);
        self
    }

    /// A control after the choice at `index`, on its line but not a part of it.
    pub fn beside(mut self, index: usize, control: impl IntoElement) -> Self {
        self.options[index].beside = Some(control.into_any_element());
        self
    }

    /// One choice per line, each with a part of its own under it.
    pub fn under(mut self, under: impl IntoIterator<Item = AnyElement>) -> Self {
        for (choice, under) in self.options.iter_mut().zip(under) {
            choice.under = Some(under);
        }
        self.vertical()
    }

    /// Called with the index of the choice picked.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

/// The circle, with its dot if it's the one chosen.
pub fn mark(checked: bool, disabled: bool, t: &Tokens) -> Div {
    let ink = if disabled {
        t.primary_disabled
    } else {
        t.primary
    };
    let dot = div().size(size::RADIO_DOT).rounded_full().bg(color(ink));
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
        .children(checked.then_some(dot))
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
        for (i, choice) in self.options.into_iter().enumerate() {
            let Choice {
                label,
                spoken,
                heading,
                help,
                swatches,
                beside,
                under,
            } = choice;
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
            let heading = heading.map(|name| {
                div()
                    .pt(size::S8)
                    .pb(size::S2)
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child(name)
            });
            // Under the label, not under its circle.
            let help = help.map(|says| {
                let id = SharedString::from(format!("{}-help-{i}", self.id));
                div()
                    .w_full()
                    .pl(size::CHECKBOX + size::S8)
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child(Truncated::new(id, says))
            });
            // Beside a control, a long one is cut short, so that the control
            // stays in reach.
            let cut = beside.is_some().then(|| {
                let id = (gpui::ElementId::from((self.id.clone(), i)), "cut");
                window.use_keyed_state(id, cx, |_, _| false)
            });
            let is_cut = cut.as_ref().is_some_and(|cut| *cut.read(cx));
            let radio = gpui_base::Radio::new(id)
                .track_focus(&focus)
                .set_position(i + 1, count)
                .checked(checked)
                .disabled(disabled)
                .accessibility_label(spoken.unwrap_or_else(|| label.clone()))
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
                .child(mark(checked, disabled, &t))
                .children(swatches.map(|all| super::colors::swatches(all, &t)))
                .when(is_cut, |r| r.tip(label.clone()))
                .child(
                    div()
                        .when_some(cut, |d, cut| {
                            d.relative()
                                .min_w_0()
                                .truncate()
                                .child(cut_off(label.clone(), cut))
                        })
                        .text_size(text::BODY)
                        .text_color(color(if disabled {
                            t.text_disabled_label
                        } else {
                            t.text
                        }))
                        .child(label),
                );
            group = group.children(heading).child(match beside {
                Some(control) => div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(size::S12)
                    .child(radio.min_w_0())
                    .child(control)
                    .into_any_element(),
                None => radio.into_any_element(),
            });
            let under = under.map(|under| div().pl(size::S24).pb(size::S8).child(under));
            group = group.children(help).children(under);
        }
        group
    }
}
