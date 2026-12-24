//! A field that opens a list of checkboxes (docs/design.md, Dropdown and
//! Checkbox): several of a few to pick from, each with how many there are of
//! it. The list stays open while they're picked.
//!
//! The view keeps a [`CheckList`] entity, gives it its lines with
//! [`CheckList::set`], and hears of [`Checked`]. The keys are a menu's: Down,
//! Enter and Space open it, the arrows move in it, Enter and Space pick once
//! they come up, and Escape closes it. Right goes to a line's "Only This".

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, deferred, div, prelude::*, AnyElement, Context, Div, EventEmitter, FocusHandle,
    IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, MouseMoveEvent, Pixels, Render, Role,
    ScrollHandle, SharedString, Subscription, Toggled, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{window_paddings, Icon};

use super::frame::{self, Cut};
use super::{checkbox, icons};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// What a line picks alone, for the ones who want just that.
const ONLY: &str = "Only This";

/// A line of the list.
#[derive(Clone)]
pub struct CheckLine {
    pub label: SharedString,
    pub icon: Option<Icon>,
    /// Off, but some of the lines under it are on.
    pub partly: bool,
    /// One of those under the title or the line before it, which has the
    /// icon.
    pub inset: bool,
    pub on: bool,
    /// How many there are of it.
    pub count: usize,
}

/// What's in the list.
#[derive(Clone)]
pub enum Item {
    /// What the lines after it are.
    Title(SharedString, Icon),
    Line(CheckLine),
}

/// What's below the lines.
#[derive(Clone, Default)]
pub struct Foot {
    /// Leads to where they're set up, unless it's empty.
    pub link: SharedString,
    pub notes: Vec<SharedString>,
}

/// The player picked something: a line by its place among the lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    Switch(usize, bool),
    Only(usize),
    /// The link was followed.
    Link,
}

impl EventEmitter<Checked> for CheckList {}

/// What's lit, by the pointer or with the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Line(usize),
    Only(usize),
    Link,
}

pub struct CheckList {
    /// What a screen reader calls it.
    name: SharedString,
    /// What the field says.
    says: SharedString,
    items: Vec<Item>,
    foot: Foot,
    open: bool,
    lit: Option<At>,
    /// Enter or Space went down in it, and hasn't come up.
    held: bool,
    /// The pointer is on the field: a press there isn't one beside the list.
    on_field: bool,
    /// Where the field ends, down the window.
    ends: Rc<Cell<Pixels>>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subs: [Subscription; 2],
}

impl CheckList {
    pub fn new(name: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        CheckList {
            name: name.into(),
            says: SharedString::default(),
            items: Vec::new(),
            foot: Foot::default(),
            open: false,
            lit: None,
            held: false,
            on_field: false,
            ends: Rc::default(),
            scroll: ScrollHandle::new(),
            _subs: [
                cx.on_blur(&focus, window, |list, _, cx| list.close(cx)),
                cx.observe_window_activation(window, |list, window, cx| {
                    if !window.is_window_active() {
                        list.close(cx);
                    }
                }),
            ],
            focus,
        }
    }

    pub fn set(
        &mut self,
        says: impl Into<SharedString>,
        items: Vec<Item>,
        foot: Foot,
        cx: &mut Context<Self>,
    ) {
        (self.says, self.items, self.foot) = (says.into(), items, foot);
        let count = self.lines().count();
        self.lit.take_if(|at| match at {
            At::Line(i) | At::Only(i) => *i >= count,
            At::Link => false,
        });
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn lines(&self) -> impl Iterator<Item = &CheckLine> {
        self.items.iter().filter_map(|item| match item {
            Item::Line(line) => Some(line),
            Item::Title(..) => None,
        })
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.open) {
            (self.lit, self.held) = (None, false);
            cx.notify();
        }
    }

    fn show(&mut self, by_key: bool, cx: &mut Context<Self>) {
        self.open = true;
        self.held = false;
        self.scroll.set_offset(Default::default());
        self.lit = by_key.then(|| self.step(None, true));
        cx.notify();
    }

    fn light(&mut self, at: At, cx: &mut Context<Self>) {
        if self.lit != Some(at) {
            self.lit = Some(at);
            cx.notify();
        }
    }

    fn pick(&mut self, at: At, cx: &mut Context<Self>) {
        match at {
            At::Line(i) => {
                if let Some(on) = self.lines().nth(i).map(|line| line.on) {
                    cx.emit(Checked::Switch(i, !on));
                }
            }
            At::Only(i) => cx.emit(Checked::Only(i)),
            At::Link => {
                self.close(cx);
                cx.emit(Checked::Link);
            }
        }
    }

    fn step(&self, at: Option<At>, down: bool) -> At {
        step(at, down, self.lines().count(), !self.foot.link.is_empty())
    }

    /// Scroll to what the keys are on, with the title over the first line and
    /// the notes under the link.
    fn reveal(&self) {
        let is_line = |item: &(usize, &Item)| matches!(item.1, Item::Line(_));
        match self.lit {
            Some(At::Line(0) | At::Only(0)) => self.scroll.scroll_to_item(0),
            // Then the notes come right after it.
            Some(At::Line(i) | At::Only(i))
                if self.foot.link.is_empty() && i + 1 == self.lines().count() =>
            {
                self.scroll.scroll_to_bottom()
            }
            Some(At::Line(i) | At::Only(i)) => {
                let mut lines = self.items.iter().enumerate().filter(is_line);
                if let Some((row, _)) = lines.nth(i) {
                    self.scroll.scroll_to_item(row);
                }
            }
            Some(At::Link) => self.scroll.scroll_to_bottom(),
            None => {}
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if ev.keystroke.modifiers.modified() {
            return;
        }
        if !self.open {
            if key == "down" {
                self.show(true, cx);
                cx.stop_propagation();
            } else if frame::is_press(ev) && !ev.is_held {
                self.held = true;
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        match key {
            // On to the next field, as from any other.
            "tab" => return self.close(cx),
            "escape" => self.close(cx),
            "down" | "up" => {
                self.lit = Some(self.step(self.lit, key == "down"));
                self.reveal();
            }
            "right" => {
                if let Some(At::Line(i)) = self.lit {
                    self.lit = Some(At::Only(i));
                }
            }
            "left" => {
                if let Some(At::Only(i)) = self.lit {
                    self.lit = Some(At::Line(i));
                }
            }
            _ if frame::is_press(ev) => self.held |= !ev.is_held,
            _ => {}
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn key_up(&mut self, ev: &KeyUpEvent, cx: &mut Context<Self>) {
        let ours = matches!(ev.keystroke.key.as_str(), "enter" | "space");
        if !ours || !std::mem::take(&mut self.held) {
            return;
        }
        cx.stop_propagation();
        cx.notify();
        match (self.open, self.lit) {
            (false, _) => self.show(true, cx),
            (true, Some(at)) => self.pick(at, cx),
            (true, None) => {}
        }
    }

    fn list(&self, window: &Window, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut place = 0;
        for item in &self.items {
            match item {
                Item::Title(title, icon) => rows.push(title_row(title, icon, t)),
                Item::Line(line) => {
                    rows.push(self.line(place, line, t, cx));
                    place += 1;
                }
            }
        }
        let lit = self.lit == Some(At::Link);
        let link = div()
            .id("link")
            .role(Role::Link)
            .aria_label(self.foot.link.clone())
            .px(size::S12)
            .h(size::LIST_ROW)
            .text_size(text::DETAIL)
            .text_color(color(t.primary))
            .cursor_pointer()
            .when(lit, |d| d.underline().aria_active_descendant())
            .on_mouse_move(cx.listener(|list, _: &MouseMoveEvent, _, cx| list.light(At::Link, cx)))
            .on_click(cx.listener(|list, _, _, cx| list.pick(At::Link, cx)))
            .child(self.foot.link.clone());
        let notes = self.foot.notes.iter().map(|note| {
            div()
                .pt(size::S4)
                .px(size::S12)
                .text_size(text::DETAIL)
                .line_height(size::LIST_ROW)
                .text_color(color(t.text_secondary))
                .child(note.clone())
        });
        // Over what's below it, down to the window's edge.
        let bottom = window.viewport_size().height - window_paddings(window).bottom;
        let room = bottom - self.ends.get() - size::S4 - size::S8;
        div()
            .absolute()
            .top(size::CONTROL + size::S4)
            .right_0()
            .w(size::CHECK_LIST)
            .occlude()
            .on_mouse_down_out(cx.listener(|list, _, _, cx| {
                if !list.on_field {
                    list.close(cx);
                }
            }))
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_popup))
            .flex()
            .flex_col()
            .max_h(room.max(size::CHECK_ROW * 2.))
            .child(
                div()
                    .id("lines")
                    .role(Role::Menu)
                    .aria_label(self.name.clone())
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .py(size::S8)
                    .children(rows)
                    .child(
                        div()
                            .flex_none()
                            .my(size::S8)
                            .h(size::LINE)
                            .bg(color(t.divider)),
                    )
                    .when(!self.foot.link.is_empty(), |d| d.child(link))
                    .children(notes),
            )
            .vertical_scrollbar(&self.scroll)
    }

    fn line(&self, i: usize, line: &CheckLine, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let on_only = self.lit == Some(At::Only(i));
        let lit = on_only || self.lit == Some(At::Line(i));
        let pressed = self.held && self.lit == Some(At::Line(i));
        let (count, ink) = match (line.on, line.count) {
            (_, 0) => (String::new(), t.text_secondary),
            (true, n) => (n.to_string(), t.text_secondary),
            (false, n) => (format!("{n} filtered"), t.positive),
        };
        let mut said = line.label.to_string();
        if !count.is_empty() {
            said = format!("{said}, {count}");
        }
        let only = div()
            .id(("only", i))
            .role(Role::MenuItem)
            .aria_label(format!("{ONLY}: {}", line.label))
            .flex_none()
            // `primary` is too dim on `hover`.
            .when(on_only, |d| d.underline().aria_active_descendant())
            .hover(|s| s.underline())
            .on_click(cx.listener(move |list, _, _, cx| {
                cx.stop_propagation();
                list.pick(At::Only(i), cx);
            }))
            .child(ONLY);
        div()
            .id(("line", i))
            .role(Role::MenuItemCheckBox)
            .aria_label(said)
            .aria_toggled(match line.on {
                true => Toggled::True,
                false if line.partly => Toggled::Mixed,
                false => Toggled::False,
            })
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .h(size::CHECK_ROW)
            .pl(size::S12)
            // The scrollbar lies over them.
            .pr(size::S16)
            .when(line.inset, |d| d.pl(size::S12 + size::ICON + size::S8))
            .cursor_pointer()
            .text_size(text::BODY)
            .text_color(color(t.text))
            .when(lit && !on_only, |d| d.aria_active_descendant())
            .when(lit, |d| {
                d.bg(color(if pressed { t.pressed } else { t.hover }))
                    .text_color(color(t.text_strong))
            })
            .active(|s| s.bg(color(t.pressed)))
            .on_mouse_move(
                cx.listener(move |list, _: &MouseMoveEvent, _, cx| list.light(At::Line(i), cx)),
            )
            .on_click(cx.listener(move |list, _, _, cx| list.pick(At::Line(i), cx)))
            .child(match line.partly && !line.on {
                true => checkbox::mark_some(t),
                false => checkbox::mark(line.on, false, t),
            })
            .when_some(line.icon.clone().filter(|_| !line.inset), |d, icon| {
                let icon = icon.size(size::ICON).flex_none();
                d.child(icon.text_color(color(t.text_secondary)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(line.label.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(text::DETAIL)
                    // In place of the count: both would leave the name no
                    // room.
                    .map(|d| match lit {
                        true => d.child(only),
                        false => d.text_color(color(ink)).child(count),
                    }),
            )
            .into_any_element()
    }
}

fn title_row(title: &SharedString, icon: &Icon, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(size::S8)
        .h(size::CHECK_ROW)
        .px(size::S12)
        .text_size(text::BODY)
        .text_color(color(t.text_secondary))
        .child(icon.clone().size(size::ICON).flex_none())
        .child(title.clone())
        .into_any_element()
}

/// Where the keys go from `at`: around the ends, with the link last, if
/// there's one.
fn step(at: Option<At>, down: bool, lines: usize, link: bool) -> At {
    let last = match link {
        true => lines,
        false => lines.saturating_sub(1),
    };
    let now = match at {
        Some(At::Line(i) | At::Only(i)) => Some(i),
        Some(At::Link) => Some(last),
        None => None,
    };
    let to = match (now, down) {
        (None, true) => 0,
        (None, false) => last,
        (Some(i), true) => (i + 1) % (last + 1),
        (Some(i), false) => i.checked_sub(1).unwrap_or(last),
    };
    match link && to == last {
        true => At::Link,
        false => At::Line(to),
    }
}

impl Render for CheckList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let focused = window.is_window_active() && self.focus.is_focused(window);
        let border = match self.open || focused {
            true => t.border_primary,
            false => t.border_field,
        };
        let arrow = icons::caret_down()
            .size(size::CARET)
            .text_color(color(t.text_secondary));
        let list = self.open.then(|| deferred(self.list(window, &t, cx)));
        let (view, ends) = (cx.entity_id(), self.ends.clone());
        let measure = canvas(
            move |bounds, _, cx| {
                if ends.replace(bounds.bottom()) != bounds.bottom() {
                    cx.defer(move |cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        );
        // The one with the focus is what a screen reader tells of.
        div()
            .id("field")
            .role(Role::ComboBox)
            .aria_label(format!("{}: {}", self.name, self.says))
            .aria_expanded(self.open)
            .relative()
            .w_full()
            .min_w_0()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|list, ev, _, cx| list.key(ev, cx)))
            .on_key_up(cx.listener(|list, ev, _, cx| list.key_up(ev, cx)))
            .child(
                div()
                    .id("press")
                    .relative()
                    .flex()
                    .items_center()
                    .h(size::CONTROL)
                    .w_full()
                    .cursor_pointer()
                    .hover(|s| s)
                    .text_size(text::BODY)
                    .text_color(color(t.text))
                    .child(
                        frame::backdrop(
                            Cut::BottomRight,
                            Some(color(t.surface_sunken)),
                            Some(color(t.hover)),
                            Some(color(t.pressed)),
                            color(border),
                        )
                        .held(self.held && !self.open),
                    )
                    .on_hover(cx.listener(|list, on: &bool, _, _| list.on_field = *on))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|list, _, window, cx| {
                            list.focus.focus(window, cx);
                            match list.open {
                                true => list.close(cx),
                                false => list.show(false, cx),
                            }
                        }),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .px(size::S8)
                            .truncate()
                            .child(self.says.clone()),
                    )
                    .child(div().relative().pr(size::S8).child(arrow))
                    .child(measure.absolute().size_full()),
            )
            .children(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_go_around_with_the_link_last() {
        assert_eq!(step(None, true, 2, true), At::Line(0));
        assert_eq!(step(Some(At::Line(0)), true, 2, true), At::Line(1));
        assert_eq!(step(Some(At::Only(1)), true, 2, true), At::Link);
        assert_eq!(step(Some(At::Link), true, 2, true), At::Line(0));
        assert_eq!(step(Some(At::Line(0)), false, 2, true), At::Link);
        assert_eq!(step(None, false, 2, true), At::Link);
        assert_eq!(step(None, true, 0, true), At::Link);
        // Without one.
        assert_eq!(step(Some(At::Line(1)), true, 2, false), At::Line(0));
        assert_eq!(step(Some(At::Line(0)), false, 2, false), At::Line(1));
    }
}
