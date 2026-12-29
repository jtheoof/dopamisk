//! Tabs (docs/design.md, Tabs): text only, the selected one in
//! `text-strong` over a 1 px `tab-underline`, the others in
//! `text-secondary`; no boxes. A tab that can be closed has a `×` at its
//! right end. A press selects, not a click: there's nothing to take
//! back. More than fit scroll sideways. Those that are named after
//! something ([`TabName`]) share the room first: their names are cut. Those that lead nowhere yet, the
//! later steps of a form, are in `text-disabled` and can't be reached.
//!
//! One stop for the Tab key: Left and Right move between the tabs, Enter
//! or Space selects, Delete closes. Behaviour from gpui-base's tabs.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Bounds, ElementId, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, Point, RenderOnce, Role, ScrollHandle, SharedString,
    Window,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::{icons, Tip as _};
use crate::panel::theme::{color, size, text, tokens};

type OnTab = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnMenu = Rc<dyn Fn(usize, Point<Pixels>, Option<Pixels>, &mut Window, &mut App)>;

/// A name that's cut where there's no room for it.
pub struct TabName {
    pub text: SharedString,
    /// Where: the rest of it stays. None is at its end.
    pub cut: Option<Range<usize>>,
    pub tip: SharedString,
    /// Before it, if it's of another kind than the others.
    pub icon: Option<IconName>,
}

#[derive(IntoElement)]
pub struct Tabs {
    id: SharedString,
    labels: Vec<SharedString>,
    /// Of the same, if they're names.
    names: Vec<TabName>,
    on_rename: Option<OnTab>,
    on_menu: Option<OnMenu>,
    field: Option<(usize, AnyElement)>,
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
            names: Vec::new(),
            on_rename: None,
            on_menu: None,
            field: None,
            selected: 0,
            on_select: None,
            on_close: None,
            closable_from: 0,
            disabled_from: usize::MAX,
            in_header: false,
        }
    }

    /// Tabs that the player can name.
    pub fn named(id: impl Into<SharedString>, names: Vec<TabName>) -> Self {
        let labels: Vec<SharedString> = names.iter().map(|n| n.text.clone()).collect();
        Tabs {
            names,
            ..Tabs::new(id, labels)
        }
    }

    /// By a double-click or F2.
    pub fn on_rename(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_rename = Some(Rc::new(f));
        self
    }

    /// By the right button at a place in the window, or by a key: then
    /// under a tab this high.
    pub fn on_menu(
        mut self,
        f: impl Fn(usize, Point<Pixels>, Option<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_menu = Some(Rc::new(f));
        self
    }

    /// What's in the place of a tab: where its name is typed.
    pub fn field(mut self, field: Option<(usize, AnyElement)>) -> Self {
        self.field = field;
        self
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
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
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
        // Keep the selected tab in sight when another is selected, or when
        // there's more or less room.
        let scroll = window.use_keyed_state(id("scroll", 0), cx, |_, _| {
            (ScrollHandle::new(), usize::MAX, 0, Pixels::ZERO)
        });
        let (handle, shown, of, room) = scroll.read(cx).clone();
        let now = (self.selected, count, handle.bounds().size.width);
        if (shown, of, room) != now {
            handle.scroll_to_item(self.selected);
            scroll.update(cx, |s, _| (s.1, s.2, s.3) = now);
        }
        let mut field = self.field.take();
        let tabs = self.labels.iter().enumerate().map(|(i, label)| {
            if let Some((_, field)) = field.take_if(|(at, _)| *at == i) {
                return field;
            }
            let name = self.names.get(i);
            let (rename, rename_key) = (self.on_rename.clone(), self.on_rename.clone());
            let (menu, menu_key) = (self.on_menu.clone(), self.on_menu.clone());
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
                .when_some(name, |d, name| {
                    let (whole, least) = widths(name, close.is_some(), window, cx);
                    d.flex_shrink(1.)
                        .w(whole)
                        .min_w(least)
                        .when(!name.tip.is_empty(), |d| d.tip(name.tip.clone()))
                })
                .when_some(menu, |d, menu| {
                    d.on_mouse_down(
                        MouseButton::Right,
                        move |ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            menu(i, ev.position, None, window, cx)
                        },
                    )
                })
                .when(rename_key.is_some() || menu_key.is_some(), |d| {
                    let place: Rc<Cell<Bounds<Pixels>>> = Rc::default();
                    let drawn = place.clone();
                    d.on_key_down(move |ev: &KeyDownEvent, window, cx| {
                        let keys = &ev.keystroke;
                        let is_menu =
                            keys.key == "menu" || (keys.key == "f10" && keys.modifiers.shift);
                        if let Some(rename) = rename_key.as_ref().filter(|_| keys.key == "f2") {
                            cx.stop_propagation();
                            rename(i, window, cx)
                        } else if let Some(menu) = menu_key.as_ref().filter(|_| is_menu) {
                            cx.stop_propagation();
                            let at = place.get();
                            menu(i, at.bottom_left(), Some(at.size.height), window, cx)
                        }
                    })
                    .child(
                        canvas(move |b, _, _| drawn.set(b), |_, _, _, _| {})
                            .absolute()
                            .inset_0(),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h_full()
                        .when(name.is_some(), |d| d.flex_1().min_w_0())
                        .px(size::S8)
                        // Before the tab hears of it, which takes the focus.
                        .when_some(press, |d, press| {
                            d.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                press(i, window, cx)
                            })
                        })
                        .map(|d| match name {
                            Some(name) => d
                                .children(name.icon.map(|icon| {
                                    let icon = Icon::new(icon).size(size::ICON_SMALL);
                                    icon.flex_none().mr(size::S4)
                                }))
                                .children(parts(name)),
                            None => d.child(label.clone()),
                        }),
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
                            .flex_none()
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
                    d.on_click(move |ev, window, cx| match &rename {
                        // Now, not as it's pressed: the tab takes the focus.
                        Some(rename) if ev.click_count() == 2 => rename(i, window, cx),
                        _ => select(i, window, cx),
                    })
                })
                .into_any_element()
        });
        let tabs: Vec<AnyElement> = tabs.collect();
        gpui_base::Tabs::new(SharedString::from(format!("{}-tabs", self.id)))
            .flex()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&handle)
            .children(tabs)
    }
}

/// Its name before what's cut, that, and the rest.
fn split(name: &TabName) -> [&str; 3] {
    let all = 0..name.text.len();
    let cut = name.cut.clone().unwrap_or(all);
    [
        &name.text[..cut.start],
        &name.text[cut.clone()],
        &name.text[cut.end..],
    ]
}

fn parts(name: &TabName) -> [AnyElement; 3] {
    let [before, cut, after] = split(name).map(|part| SharedString::from(part.to_string()));
    let whole = |part| div().flex_none().child(part).into_any_element();
    // Higher than the letters: what's cut is cut below them too.
    let cut = div().min_w_0().truncate().line_height(size::TAB).child(cut);
    [whole(before), cut.into_any_element(), whole(after)]
}

/// How wide a tab is with all of its name, and at least.
fn widths(name: &TabName, closes: bool, window: &Window, cx: &App) -> (Pixels, Pixels) {
    let mut style = window.text_style();
    style.font_family = crate::panel::theme::font(cx);
    let measure = |text: &str| {
        let (text, run) = (
            SharedString::from(text.to_string()),
            style.to_run(text.len()),
        );
        let system = window.text_system();
        system.shape_line(text, text::BODY, &[run], None).width
    };
    let around = size::S8 * 2. + size::LINE * 2.;
    let around = if closes {
        around + size::TAB_CLOSE
    } else {
        around
    };
    let around = match name.icon {
        Some(_) => around + size::ICON_SMALL + size::S4,
        None => around,
    };
    let [before, _, after] = split(name);
    let kept = measure(before) + measure(after) + size::TAB_CUT;
    // A pixel more, as the width is rounded where it's drawn.
    let whole = (measure(&name.text) + around).ceil() + size::LINE;
    match whole <= size::TAB_WHOLE {
        true => (whole, whole),
        false => (whole, (kept + around).ceil().min(whole)),
    }
}
