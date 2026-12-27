//! Checkbox (docs/design.md, Checkbox): a 16 px black square with a 1 px
//! grey border, the check mark in `primary`, the label right of it in
//! `text`, on a 28 px row. Hover fills the box and label with `hover`;
//! keyboard focus draws the ring around them. Disabled: the mark in
//! `primary-disabled`, the label in `text-disabled-label`. Space toggles
//! it. Behaviour from gpui-base's unstyled checkbox.

use std::rc::Rc;

use gpui::{
    div, prelude::*, App, Div, ElementId, FocusHandle, IntoElement, RenderOnce, SharedString,
    Window,
};
use gpui_base::CheckboxState;
use gpui_component::{Icon, IconName};

use super::frame::{self, Cut, KeyPress};
use super::layout::{cut_off, Tip};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

type OnChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: Option<SharedString>,
    truncate: bool,
    /// For a tooltip of its own, with what's cut off before it.
    told: Option<Option<SharedString>>,
    icon: Option<Icon>,
    accessibility_label: Option<SharedString>,
    checked: bool,
    some: bool,
    disabled: bool,
    focus: Option<FocusHandle>,
    on_change: Option<OnChange>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Checkbox {
            id: id.into(),
            label: None,
            truncate: false,
            told: None,
            icon: None,
            accessibility_label: None,
            checked: false,
            some: false,
            disabled: false,
            focus: None,
            on_change: None,
        }
    }

    /// The label right of the box, in Title Case.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Cut the label off where there's no room for it.
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }

    /// The same, and a tooltip has all of the label then, and `note` in any
    /// case.
    pub fn truncate_told(mut self, note: Option<String>) -> Self {
        self.told = Some(note.map(Into::into));
        self.truncate()
    }

    /// Before the label: what stands for it elsewhere.
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// What a screen reader says, for a box whose text is next to it and
    /// too long for a label.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Not checked, but some of what it's for is: a dash instead.
    pub fn some(mut self, some: bool) -> Self {
        self.some = some;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// With a focus of the screen's own, to put the keyboard on it.
    pub fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// Called with the new value.
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

/// The box of what has others under it, only some of which are checked.
pub fn mark_some(t: &Tokens) -> Div {
    let dash = div().w(size::CHECK_MARK - size::S4).h(size::LINE * 2.);
    mark(false, false, t).child(dash.bg(color(t.primary)))
}

/// The box, with its mark if it's checked.
pub fn mark(checked: bool, disabled: bool, t: &Tokens) -> Div {
    let ink = if disabled {
        t.primary_disabled
    } else {
        t.primary
    };
    let check = Icon::new(IconName::Check)
        .size(size::CHECK_MARK)
        .text_color(color(ink));
    div()
        .flex_none()
        .size(size::CHECKBOX)
        .flex()
        .items_center()
        .justify_center()
        .bg(color(t.checkbox_fill))
        .border_1()
        .border_color(color(t.checkbox_border))
        .children(checked.then_some(check))
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = self.focus.unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let ring = frame::shows_ring(&focus, window);
        let keys = KeyPress::new(&self.id, &focus, window, cx);
        let disabled = self.disabled;
        let tip_id: ElementId = (self.id.clone(), "tip").into();
        let cut =
            (self.told.is_some()).then(|| window.use_keyed_state(tip_id.clone(), cx, |_, _| false));
        let mut base = gpui_base::Checkbox::new(self.id)
            .track_focus(&focus)
            .checked(self.checked)
            .disabled(disabled)
            .relative()
            .flex()
            .items_center()
            .gap(size::S8)
            .h(size::CHECK_ROW)
            // The hover fill reaches a little past the box and the label;
            // the margin keeps the box on the column's edge.
            .px(size::S4)
            .ml(-size::S4)
            .when(!disabled, |c| {
                keys.listen(
                    c.cursor_pointer()
                        .hover(|s| s.bg(color(t.hover)))
                        .active(|s| s.bg(color(t.pressed))),
                )
                .when(keys.down, |c| c.bg(color(t.pressed)))
            })
            .child(match self.some && !self.checked {
                true => mark_some(&t),
                false => mark(self.checked, disabled, &t),
            })
            .when(ring, |c| {
                c.child(frame::focus_ring(Cut::None, color(t.border_primary)))
            });
        if let Some(icon) = self.icon {
            let ink = if disabled {
                t.text_disabled_label
            } else {
                t.text_secondary
            };
            base = base.child(icon.size(size::ICON).text_color(color(ink)));
        }
        if let Some(label) = &self.label {
            base = base.accessibility_label(label.clone()).child(
                div()
                    .text_size(text::BODY)
                    .when(self.truncate, |d| d.min_w_0().truncate())
                    .when_some(cut.clone(), |d, cut| {
                        d.relative().child(cut_off(label.clone(), cut))
                    })
                    .text_color(color(if disabled {
                        t.text_disabled_label
                    } else {
                        t.text
                    }))
                    .child(label.clone()),
            );
        }
        if let Some(label) = self.accessibility_label {
            base = base.accessibility_label(label);
        }
        if let Some(f) = self.on_change {
            base = base.on_change(move |state, _, w, cx| f(state == CheckboxState::Checked, w, cx));
        }
        // Hug the box and label, not the column's width.
        let base = base.when(self.truncate, |c| c.min_w_0());
        let Some((note, cut)) = self.told.zip(cut) else {
            return div().flex().child(base).into_any_element();
        };
        let all = self.label.filter(|_| *cut.read(cx));
        let tip: Vec<SharedString> = all.into_iter().chain(note).collect();
        let base = div().id(tip_id).flex().min_w_0().child(base);
        let base = base.when(!tip.is_empty(), |d| d.tip(tip.join("\n")));
        div().flex().child(base).into_any_element()
    }
}
