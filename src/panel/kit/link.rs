//! Link (docs/design.md, Link): a web address in `primary`, underlined
//! under the pointer and from the moment it's pressed. A click, Enter or
//! Space opens it in the browser.

use gpui::{div, prelude::*, App, ElementId, IntoElement, RenderOnce, SharedString, Window};

use super::{frame, Tip};
use crate::panel::theme::{color, tokens};

#[derive(IntoElement)]
pub struct Link {
    id: ElementId,
    url: SharedString,
    label: Option<SharedString>,
    tip: Option<SharedString>,
}

impl Link {
    pub fn new(id: impl Into<ElementId>, url: impl Into<SharedString>) -> Self {
        Link {
            id: id.into(),
            url: url.into(),
            label: None,
            tip: None,
        }
    }

    /// What it says, when that isn't the address.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// A tooltip, for what the label leaves out.
    pub fn tip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into());
        self
    }
}

impl RenderOnce for Link {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let ring = frame::shows_ring(&focus, window);
        let (click, key) = (self.url.clone(), self.url.clone());
        div()
            .id(self.id)
            .track_focus(&focus)
            .relative()
            .min_w_0()
            .cursor_pointer()
            .text_color(color(t.primary))
            .hover(|s| s.underline())
            .active(|s| s.underline().text_color(color(t.text_strong)))
            .on_click(move |_, _, cx| cx.open_url(&click))
            .on_key_down(move |ev, _, cx| {
                if frame::is_press(ev) {
                    cx.stop_propagation();
                    cx.open_url(&key);
                }
            })
            .child(self.label.unwrap_or(self.url))
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
            .when_some(self.tip, |d, tip| d.tip(tip))
    }
}
