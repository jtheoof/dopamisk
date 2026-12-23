//! Tabs (docs/design.md, Tabs): text only, the selected one in
//! `text-strong` over a 1 px `tab-underline`, the others in
//! `text-secondary`; no boxes. A tab that can be closed has a `×` at its
//! right end. A press selects, not a click: there's nothing to take
//! back. More than fit scroll sideways. Those that lead nowhere yet, the
//! later steps of a form, are in `text-disabled` and can't be reached.
//!
//! One stop for the Tab key: Left and Right move between the tabs, Enter
//! or Space selects, Delete closes. Behaviour from gpui-base's tabs.

use std::rc::Rc;

use gpui::{
    div, prelude::*, App, ElementId, IntoElement, KeyDownEvent, MouseButton, RenderOnce, Role,
    ScrollHandle, SharedString, Window,
};
use gpui_component::Icon;

use super::{icons, Tip as _};
use crate::panel::theme::{color, size, text, tokens};

type OnTab = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Tabs {
    id: SharedString,
    labels: Vec<SharedString>,
    selected: usize,
    on_select: Option<OnTab>,
    on_close: Option<OnTab>,
    closable_from: usize,
    disabled_from: usize,
    in_header: bool,
}

impl Tabs {
    /// `labels` in Title Case, left to right.
    pub fn new(
        id: impl Into<SharedString>,
        labels: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        Tabs {
            id: id.into(),
            labels: labels.into_iter().map(Into::into).collect(),
            selected: 0,
            on_select: None,
            on_close: None,
            closable_from: 0,
            disabled_from: usize::MAX,
            in_header: false,
        }
    }

    pub fn selected(mut self, index: usize) -> Self {
        self.selected = index;
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    /// In a window's title bar: as high as that.
    pub fn in_header(mut self) -> Self {
        self.in_header = true;
        self
    }

    /// The tabs can be closed: a `×` on each.
    pub fn on_close(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    /// The tabs before `index` always stay, and have no `×`.
    pub fn closable_from(mut self, index: usize) -> Self {
        self.closable_from = index;
        self
    }

    /// The tab `index` and those after it can't be selected yet.
    pub fn disabled_from(mut self, index: usize) -> Self {
        self.disabled_from = index;
        self
    }
}

impl RenderOnce for Tabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let count = self.labels.len();
        let id = |part: &str, i: usize| -> ElementId {
            ElementId::NamedInteger(format!("{}-{part}", self.id).into(), i as u64)
        };
        let height = match self.in_header {
            true => size::WINDOW_HEADER - size::LINE,
            false => size::TAB,
        };
        let ring = window.is_window_active();
        // Keep the selected tab in sight when another is selected.
        let scroll = window.use_keyed_state(id("scroll", 0), cx, |_, _| {
            (ScrollHandle::new(), usize::MAX, 0)
        });
        let (handle, shown, of) = scroll.read(cx).clone();
        if (shown, of) != (self.selected, count) {
            handle.scroll_to_item(self.selected);
            scroll.update(cx, |s, _| (s.1, s.2) = (self.selected, count));
        }
        let tabs = self.labels.iter().enumerate().map(|(i, label)| {
            let selected = i == self.selected;
            let disabled = i >= self.disabled_from;
            let select = self.on_select.clone().filter(|_| !disabled);
            let press = select.clone();
            let close = self.on_close.clone().filter(|_| i >= self.closable_from);
            let close_key = close.clone();
            gpui_base::Tab::new(id("tab", i))
                .selected(selected)
                .disabled(disabled)
                .set_position(i + 1, count)
                .accessibility_label(label.clone())
                .relative()
                .flex_none()
                .h(height)
                .whitespace_nowrap()
                .text_size(text::BODY)
                .text_color(color(match (selected, disabled) {
                    (true, _) => t.text_strong,
                    (false, true) => t.text_disabled,
                    (false, false) => t.text_secondary,
                }))
                .border_1()
                .border_color(gpui::transparent_black())
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.text_color(color(t.text_strong)))
                })
                .when(ring, |d| {
                    d.focus_visible(|s| s.border_color(color(t.border_primary)))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h_full()
                        .px(size::S8)
                        // Before the tab hears of it, which takes the focus.
                        .when_some(press, |d, press| {
                            d.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                press(i, window, cx)
                            })
                        })
                        .child(label.clone()),
                )
                .when(selected, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(size::S8)
                            .right(size::S8)
                            .bottom_0()
                            .h(size::LINE)
                            .bg(color(t.tab_underline)),
                    )
                })
                .when_some(close, |d, close| {
                    d.child(
                        div()
                            .id(id("close", i))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(size::TAB_CLOSE)
                            .text_color(color(t.text_secondary))
                            .hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
                            .active(|s| s.bg(color(t.pressed)))
                            .role(Role::Button)
                            .aria_label(format!("Close {label}"))
                            .tip("Close (Delete)")
                            // Not a press of the tab.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                close(i, window, cx)
                            })
                            .child(Icon::new(icons::REMOVE).size(size::ICON_SMALL)),
                    )
                })
                .when_some(close_key, |d, close| {
                    d.on_key_down(move |ev: &KeyDownEvent, window, cx| {
                        if ev.keystroke.key == "delete" && !ev.keystroke.modifiers.modified() {
                            close(i, window, cx)
                        }
                    })
                })
                // From the keyboard or a screen reader; a press did it.
                .when_some(select, |d, select| {
                    d.on_click(move |_, window, cx| select(i, window, cx))
                })
        });
        gpui_base::Tabs::new(SharedString::from(format!("{}-tabs", self.id)))
            .flex()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&handle)
            .children(tabs)
    }
}
