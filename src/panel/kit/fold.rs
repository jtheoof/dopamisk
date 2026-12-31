//! A title that folds what's under it (docs/design.md, Folding titles): a
//! caret, then the words, as a [`super::GroupHeader`]'s. A click anywhere on
//! it, Enter or Space opens or closes it.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, ElementId, IntoElement, Role, SharedString, Window};

use super::{frame, icons};
use crate::panel::theme::{color, size, text, tokens};

#[derive(IntoElement)]
pub struct FoldTitle {
    id: ElementId,
    text: SharedString,
    open: bool,
    on_click: Rc<dyn Fn(&mut App)>,
    trailing: Option<AnyElement>,
}

impl FoldTitle {
    /// `on_click` is to open or close it, which is `open` now.
    pub fn new(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        open: bool,
        on_click: impl Fn(&mut App) + 'static,
    ) -> Self {
        FoldTitle {
            id: id.into(),
            text: text.into(),
            open,
            on_click: Rc::new(on_click),
            trailing: None,
        }
    }

    /// What's the most telling of what it folds, at the right end.
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }
}

impl RenderOnce for FoldTitle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let own = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = own.read(cx).clone().tab_stop(true);
        let ring = frame::shows_ring(&focus, window);
        let (click, key) = (self.on_click.clone(), self.on_click);
        let caret = match self.open {
            true => icons::caret_down(),
            false => icons::caret_right(),
        };
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.text.clone())
            .aria_expanded(self.open)
            .track_focus(&focus)
            .relative()
            .flex()
            .items_center()
            .gap(size::S4)
            .h(size::TABLE_ROW)
            .px(size::S8)
            .cursor_pointer()
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .hover(|s| s.bg(color(t.hover)).text_color(color(t.text)))
            .active(|s| s.bg(color(t.pressed)))
            .on_click(move |ev, _, cx| {
                if frame::is_follow(ev) {
                    click(cx)
                }
            })
            .on_key_down(move |ev, _, cx| {
                if frame::is_press(ev) {
                    cx.stop_propagation();
                    if frame::follows(ev) {
                        key(cx);
                    }
                }
            })
            .child(caret.flex_none().size(size::ICON_SMALL))
            .child(div().flex_none().child(self.text))
            .children(self.trailing)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
    }
}
