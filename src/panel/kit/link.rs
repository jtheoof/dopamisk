//! Link (docs/design.md, Link): a web address in `primary`, underlined
//! under the pointer and from the moment it's pressed. A click, Enter or
//! Space opens it in the browser, or does what it's told instead.

use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, ElementId, FocusHandle, Hsla, IntoElement, MouseButton,
    RenderOnce, Role, SharedString, Window,
};

use super::{frame, icons, Tip};
use crate::panel::theme::{color, size, tokens};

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
    open: Option<bool>,
    only_caret: bool,
    disabled: bool,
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
            open: None,
            only_caret: false,
            disabled: false,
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

    /// It shows or hides what's with it, which is `open` now: a caret says so.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Beside what it opens the caret is enough: only a screen reader says
    /// the label.
    pub fn only_caret(mut self) -> Self {
        self.only_caret = true;
        self
    }

    /// With a focus of the screen's own, to put the keyboard on it.
    pub fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// What it does is under way, or can't be done now: in `text-disabled`,
    /// if it has no `ink`.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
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
        if self.disabled {
            return div()
                .id(self.id)
                .role(Role::Link)
                .aria_label(label.clone())
                // It keeps the focus for when it can be pressed again.
                .track_focus(&focus)
                .relative()
                .min_w_0()
                .text_color(self.ink.unwrap_or(color(t.text_disabled)))
                .child(label)
                .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))));
        }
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
            .when(!self.only_caret, |d| d.child(label))
            .when_some(self.open, |d, open| {
                let caret = match open {
                    true => icons::caret_up(),
                    false => icons::caret_down(),
                };
                d.flex()
                    .items_center()
                    .gap(size::S4)
                    .aria_expanded(open)
                    .child(caret.flex_none().size(size::ICON_SMALL))
            })
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
            .when_some(self.tip, |d, tip| d.tip(tip))
    }
}

/// A name with a web page, or a picture for it, in a table or a message: as
/// it would be without one, but underlined under the pointer, and in
/// `text-strong` if it has no colour of its own. A click on it is none on the
/// row it's in. The keyboard only gets there with `focus` or `tab_stop`.
#[derive(IntoElement)]
pub struct NameLink {
    id: ElementId,
    url: SharedString,
    /// What a screen reader says, and its tooltip if it has no other.
    said: SharedString,
    tip: Option<SharedString>,
    focus: Option<FocusHandle>,
    tab_stop: bool,
    child: AnyElement,
}

impl NameLink {
    pub fn new(
        id: impl Into<ElementId>,
        url: impl Into<SharedString>,
        said: impl Into<SharedString>,
        child: impl IntoElement,
    ) -> Self {
        NameLink {
            id: id.into(),
            url: url.into(),
            said: said.into(),
            tip: None,
            focus: None,
            tab_stop: false,
            child: child.into_any_element(),
        }
    }

    pub fn tip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into());
        self
    }

    pub fn tab_stop(mut self) -> Self {
        self.tab_stop = true;
        self
    }

    /// With a focus of the screen's own.
    pub fn focus(mut self, focus: Option<FocusHandle>) -> Self {
        self.focus = focus;
        self
    }
}

impl RenderOnce for NameLink {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = self.focus.or_else(|| {
            let own = || window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
            self.tab_stop
                .then(own)
                .map(|own| own.read(cx).clone().tab_stop(true))
        });
        let ring = (focus.as_ref()).is_some_and(|f| frame::shows_ring(f, window));
        let (url, by_key) = (self.url.clone(), self.url);
        div()
            .id(self.id)
            .role(Role::Link)
            .aria_label(self.said.clone())
            .relative()
            .min_w_0()
            .cursor_pointer()
            .hover(|s| s.underline().text_color(color(t.text_strong)))
            // Or the row would look pressed.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |ev, _, cx| {
                cx.stop_propagation();
                if frame::is_follow(ev) {
                    cx.open_url(&url);
                }
            })
            .when_some(focus, |d, focus| {
                d.track_focus(&focus).on_key_down(move |ev, _, cx| {
                    if frame::is_press(ev) {
                        cx.stop_propagation();
                        if frame::follows(ev) {
                            cx.open_url(&by_key);
                        }
                    }
                })
            })
            .child(self.child)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
            .tip(self.tip.unwrap_or(self.said))
    }
}
