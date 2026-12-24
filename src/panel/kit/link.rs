//! Link (docs/design.md, Link): a web address in `primary`, underlined
//! under the pointer and from the moment it's pressed. A click, Enter or
//! Space opens it in the browser, or does what it's told instead.

use std::rc::Rc;

use gpui::{
    div, prelude::*, App, ElementId, FocusHandle, Hsla, IntoElement, RenderOnce, Role,
    SharedString, Window,
};

use super::{frame, Tip};
use crate::panel::theme::{color, tokens};

type Follow = Rc<dyn Fn(&mut App)>;

#[derive(IntoElement)]
pub struct Link {
    id: ElementId,
    url: SharedString,
    label: Option<SharedString>,
    tip: Option<SharedString>,
    follow: Option<Follow>,
    focus: Option<FocusHandle>,
    ink: Option<Hsla>,
}

impl Link {
    pub fn new(id: impl Into<ElementId>, url: impl Into<SharedString>) -> Self {
        Link {
            id: id.into(),
            url: url.into(),
            label: None,
            tip: None,
            follow: None,
            focus: None,
            ink: None,
        }
    }

    /// A link to something of Dopamisk's, which `follow` shows.
    pub fn to(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        follow: impl Fn(&mut App) + 'static,
    ) -> Self {
        let mut link = Link::new(id, label);
        link.follow = Some(Rc::new(follow));
        link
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

    /// In another colour, on a fill that `primary` can't be read on.
    pub fn ink(mut self, ink: Hsla) -> Self {
        self.ink = Some(ink);
        self
    }

    /// With a focus of the screen's own, to put the keyboard on it.
    pub fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }
}

impl RenderOnce for Link {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = self.focus.unwrap_or_else(|| {
            let own = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
            own.read(cx).clone()
        });
        let focus = focus.tab_stop(true);
        let ring = frame::shows_ring(&focus, window);
        let url = self.url.clone();
        let click = (self.follow).unwrap_or_else(|| Rc::new(move |cx| cx.open_url(&url)));
        let key = click.clone();
        let label = self.label.unwrap_or(self.url);
        div()
            .id(self.id)
            .role(Role::Link)
            .aria_label(label.clone())
            .track_focus(&focus)
            .relative()
            .min_w_0()
            .cursor_pointer()
            .text_color(self.ink.unwrap_or(color(t.primary)))
            .hover(|s| s.underline())
            .active(|s| s.underline().text_color(color(t.text_strong)))
            // Not for the row it's in as well.
            .on_click(move |ev, _, cx| {
                cx.stop_propagation();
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
            .child(label)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
            .when_some(self.tip, |d, tip| d.tip(tip))
    }
}
