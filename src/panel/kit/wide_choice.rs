//! Wide choice (docs/design.md, Wide choice): one of a few, alone on its
//! page, each with an icon and a line on what it is. A button across the
//! whole width: picking one goes on. The one picked before is filled with
//! `selected`, its border in `border-primary`.

use std::rc::Rc;

use gpui::{
    div, prelude::*, App, ElementId, FocusHandle, IntoElement, RenderOnce, SharedString, Window,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::frame::{self, Cut, KeyPress};
use crate::panel::theme::{color, size, text, tokens};

type OnPick = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct WideChoice {
    id: ElementId,
    icon: IconName,
    name: SharedString,
    says: SharedString,
    picked: bool,
    focus: Option<FocusHandle>,
    on_pick: Option<OnPick>,
}

impl WideChoice {
    /// `name` in Title Case; `says` what it is, in a sentence.
    pub fn new(
        id: impl Into<ElementId>,
        icon: IconName,
        name: impl Into<SharedString>,
        says: impl Into<SharedString>,
    ) -> Self {
        WideChoice {
            id: id.into(),
            icon,
            name: name.into(),
            says: says.into(),
            picked: false,
            focus: None,
            on_pick: None,
        }
    }

    /// It's the one picked before.
    pub fn picked(mut self, picked: bool) -> Self {
        self.picked = picked;
        self
    }

    /// For the keyboard to be put on it.
    pub fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_pick(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for WideChoice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = self.focus.unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let keys = KeyPress::new(&self.id, &focus, window, cx);
        let ring = frame::shows_ring(&focus, window);
        let (inside, border) = if self.picked {
            (t.selected, t.border_primary)
        } else {
            (t.control_fill, t.border_control)
        };
        let words = div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            // As other text's: a button's is the height of its letters.
            .line_height(gpui::phi())
            .child(
                div()
                    .text_size(text::BODY)
                    .text_color(color(t.text_strong))
                    .child(self.name.clone()),
            )
            .child(
                div()
                    .text_size(text::DETAIL)
                    // `text-secondary` is too faint on these fills.
                    .text_color(color(t.text))
                    .child(self.says.clone()),
            );
        let button = gpui_base::Button::new(self.id)
            .track_focus(&focus)
            .accessibility_label(format!("{}: {}", self.name, self.says))
            .relative()
            .w_full()
            .items_start()
            .justify_start()
            .gap(size::S12)
            .p(size::S12)
            .cursor_pointer()
            .hover(|s| s);
        keys.listen(button)
            .child(
                frame::backdrop(
                    Cut::BottomRight,
                    Some(color(inside)),
                    Some(color(t.hover)),
                    Some(color(t.pressed)),
                    color(border),
                )
                .held(keys.down),
            )
            .when(ring, |b| {
                b.child(frame::focus_ring(Cut::BottomRight, color(t.border_primary)))
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .text_color(color(t.text))
                    .child(Icon::new(self.icon).size(size::NAV_ICON)),
            )
            .child(words)
            .when_some(self.on_pick, |b, f| {
                b.on_click(move |_, window, cx| f(window, cx))
            })
    }
}
