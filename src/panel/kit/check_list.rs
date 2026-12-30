//! A field that opens a list of checkboxes (docs/design.md, Dropdown and
//! Checkbox): several of a few to pick from, each with how many there are of
//! it. The list stays open while they're picked.
//!
//! The view keeps a [`CheckList`] entity, gives it its lines with
//! [`CheckList::set`], and hears of [`Checked`]. The keys are a menu's: Down,
//! Enter and Space open it, the arrows move in it, Enter and Space pick once
//! they come up, and Escape closes it. Right goes to a line's "Only This"
//! and its bell, or first lists what's under it, and Left goes back.
//!
//! With more than one to pick from, a first line picks them all, or none.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, deferred, div, prelude::*, AnyElement, Bounds, Context, Div, EventEmitter, FocusHandle,
    IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, MouseMoveEvent, Pixels, Render,
    RenderImage, Role, ScrollHandle, SharedString, Subscription, Toggled, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{window_paddings, Icon};

use super::frame::{self, Cut};
use super::{checkbox, icons, picture, Tip, Truncated};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// What a line picks alone, for the ones who want just that.
const ONLY: &str = "Only This";

/// A line of the list.
#[derive(Clone, Default)]
pub struct CheckLine {
    pub label: SharedString,
    pub icon: Option<Icon>,
    /// In the place of the icon, once it's there.
    pub picture: Option<Arc<RenderImage>>,
    /// It has lines under it, which are listed or not: a caret says so.
    pub open: Option<bool>,
    /// Off, but some of the lines under it are on.
    pub partly: bool,
    /// One of those under the title or the line before it, which has the
    /// icon.
    pub inset: bool,
    pub on: bool,
    /// How many there are of it.
    pub count: usize,
    pub bell: Option<Bell>,
}

/// Whether there's an alert for what a line is, at its end. It leads there.
#[derive(Clone)]
pub struct Bell {
    pub on: bool,
    /// What a press does.
    pub does: SharedString,
}

/// What's in the list.
#[derive(Clone)]
pub enum Item {
    /// What the lines after it are.
    Title(SharedString, Icon),
    /// What the boxes and the bells of the lines after it are for.
    Heads(SharedString, SharedString),
    Line(CheckLine),
}

/// What's below the lines.
#[derive(Clone, Default)]
pub struct Foot {
    /// Leads to where they're set up, unless it's empty.
    pub link: SharedString,
    pub notes: Vec<SharedString>,
}

impl Foot {
    fn is_empty(&self) -> bool {
        self.link.is_empty() && self.notes.is_empty()
    }
}

/// The player picked something: a line by its place among the lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    /// All of them, or none.
    All(bool),
    Switch(usize, bool),
    Only(usize),
    /// List the lines under it, or don't any more.
    Open(usize),
    /// The bell of a line was pressed.
    Bell(usize),
    /// The link was followed.
    Link,
}

impl EventEmitter<Checked> for CheckList {}

/// What's lit, by the pointer or with the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// The line that's for all.
    All,
    Line(usize),
    Only(usize),
    Bell(usize),
    Link,
}

impl At {
    /// The line it's on, or what's in it.
    fn line(self) -> Option<usize> {
        match self {
            At::Line(i) | At::Only(i) | At::Bell(i) => Some(i),
            At::All | At::Link => None,
        }
    }
}

/// How many of the lines are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ticked {
    None,
    Some,
    All,
}

impl Ticked {
    /// Each on, or only some of what's under it.
    fn of(lines: impl Iterator<Item = (bool, bool)>) -> Ticked {
        let (mut any, mut all) = (false, true);
        for (on, partly) in lines {
            any |= on || partly;
            all &= on;
        }
        match (any, all) {
            (true, true) => Ticked::All,
            (true, false) => Ticked::Some,
            (false, _) => Ticked::None,
        }
    }
}

pub struct CheckList {
    /// What a screen reader calls it.
    name: SharedString,
    /// What the line for all says, as the field does when all are on.
    all: SharedString,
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
    /// It has nothing to pick from.
    disabled: bool,
    /// How wide the list is, where the window has the room.
    wide: Pixels,
    /// Where the field is in the window.
    place: Rc<Cell<Bounds<Pixels>>>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subs: [Subscription; 2],
}

impl CheckList {
    pub fn new(name: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        let name = name.into();
        CheckList {
            all: format!("All {name}").into(),
            name,
            says: SharedString::default(),
            items: Vec::new(),
            foot: Foot::default(),
            open: false,
            lit: None,
            held: false,
            on_field: false,
            disabled: false,
            wide: size::CHECK_LIST,
            place: Rc::default(),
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
        let has_all = self.has_all();
        self.lit.take_if(|at| match at {
            At::All => !has_all,
            at => at.line().is_some_and(|i| i >= count),
        });
        cx.notify();
    }

    /// What all of them are called, where it isn't "All" and its name.
    pub fn all_called(mut self, all: impl Into<SharedString>) -> Self {
        self.all = all.into();
        self
    }

    /// With room for longer labels that have a bell as well.
    pub fn wide(mut self) -> Self {
        self.wide = size::CHECK_LIST_WIDE;
        self
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.focus = self.focus.clone().tab_stop(!disabled);
            self.close(cx);
            cx.notify();
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn lines(&self) -> impl Iterator<Item = &CheckLine> {
        self.items.iter().filter_map(|item| match item {
            Item::Line(line) => Some(line),
            Item::Title(..) | Item::Heads(..) => None,
        })
    }

    /// Whether there's a line for all: with one there's nothing to choose.
    fn has_all(&self) -> bool {
        self.lines().nth(1).is_some()
    }

    fn ticked(&self) -> Ticked {
        Ticked::of(self.lines().map(|line| (line.on, line.partly)))
    }

    /// Whether what's under this line is listed, if there's anything.
    fn opens(&self, line: usize) -> Option<bool> {
        self.lines().nth(line)?.open
    }

    fn has_bell(&self, line: usize) -> bool {
        self.lines().nth(line).is_some_and(|l| l.bell.is_some())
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
            At::All => cx.emit(Checked::All(self.ticked() != Ticked::All)),
            At::Line(i) => {
                if let Some(on) = self.lines().nth(i).map(|line| line.on) {
                    cx.emit(Checked::Switch(i, !on));
                }
            }
            At::Only(i) => cx.emit(Checked::Only(i)),
            At::Bell(i) => {
                self.close(cx);
                cx.emit(Checked::Bell(i));
            }
            At::Link => {
                self.close(cx);
                cx.emit(Checked::Link);
            }
        }
    }

    fn step(&self, at: Option<At>, down: bool) -> At {
        let ends = (self.has_all(), !self.foot.link.is_empty());
        step(at, down, self.lines().count(), ends)
    }

    /// Scroll to what the keys are on, with the title over the first line and
    /// the notes under the link.
    fn reveal(&self) {
        let is_line = |item: &(usize, &Item)| matches!(item.1, Item::Line(_));
        // The line for all and what divides it from the others.
        let before = if self.has_all() { 2 } else { 0 };
        if self.lit == Some(At::All) {
            return self.scroll.scroll_to_item(0);
        }
        match self.lit.map(|at| at.line()) {
            Some(Some(0)) => self.scroll.scroll_to_item(before),
            // Then the notes come right after it.
            Some(Some(i)) if self.foot.link.is_empty() && i + 1 == self.lines().count() => {
                self.scroll.scroll_to_bottom()
            }
            Some(Some(i)) => {
                let mut lines = self.items.iter().enumerate().filter(is_line);
                if let Some((row, _)) = lines.nth(i) {
                    self.scroll.scroll_to_item(before + row);
                }
            }
            Some(None) => self.scroll.scroll_to_bottom(),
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
            "right" => match self.lit {
                Some(At::Line(i)) if self.opens(i) == Some(false) => cx.emit(Checked::Open(i)),
                Some(At::Line(i)) => self.lit = Some(At::Only(i)),
                Some(At::Only(i)) if self.has_bell(i) => self.lit = Some(At::Bell(i)),
                _ => {}
            },
            "left" => match self.lit {
                Some(At::Only(i)) => self.lit = Some(At::Line(i)),
                Some(At::Bell(i)) => self.lit = Some(At::Only(i)),
                Some(At::Line(i)) if self.opens(i) == Some(true) => cx.emit(Checked::Open(i)),
                _ => {}
            },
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
        let divider = || {
            let line = div().flex_none().my(size::S8).h(size::LINE);
            line.bg(color(t.divider))
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if self.has_all() {
            rows.push(self.all_line(t, cx));
            rows.push(divider().into_any_element());
        }
        let mut place = 0;
        for item in &self.items {
            match item {
                Item::Title(title, icon) => rows.push(title_row(title, icon, t)),
                Item::Heads(boxes, bells) => rows.push(heads_row(boxes, bells, t)),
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
        let (whole, frame) = (window.viewport_size(), window_paddings(window));
        let place = self.place.get();
        let room = whole.height - frame.bottom - place.bottom() - size::S4 - size::S8;
        let (left, wide) = beside(
            (place.left(), place.right()),
            (frame.left + size::S8, whole.width - frame.right - size::S8),
            self.wide,
        );
        div()
            .absolute()
            .top(size::CONTROL + size::S4)
            .left(left)
            .w(wide)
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
                    .when(!self.foot.is_empty(), |d| d.child(divider()))
                    .when(!self.foot.link.is_empty(), |d| d.child(link))
                    .children(notes),
            )
            .vertical_scrollbar(&self.scroll)
    }

    /// The line that ticks all, or none if all are.
    fn all_line(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let ticked = self.ticked();
        let lit = self.lit == Some(At::All);
        let label = self.all.clone();
        div()
            .id("all")
            .role(Role::MenuItemCheckBox)
            .aria_label(label.clone())
            .aria_toggled(match ticked {
                Ticked::All => Toggled::True,
                Ticked::Some => Toggled::Mixed,
                Ticked::None => Toggled::False,
            })
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .h(size::CHECK_ROW)
            .pl(size::S12)
            .pr(size::S16)
            .cursor_pointer()
            .text_size(text::BODY)
            .text_color(color(t.text))
            .when(lit, |d| {
                d.aria_active_descendant()
                    .bg(color(if self.held { t.pressed } else { t.hover }))
                    .text_color(color(t.text_strong))
            })
            .active(|s| s.bg(color(t.pressed)))
            .on_mouse_move(cx.listener(|list, _: &MouseMoveEvent, _, cx| list.light(At::All, cx)))
            .on_click(cx.listener(|list, _, _, cx| list.pick(At::All, cx)))
            // In line with the boxes that have a caret before them.
            .when(self.lines().any(|line| line.open.is_some()), |d| {
                d.child(div().flex_none().w(size::ICON))
            })
            .child(match ticked {
                Ticked::Some => checkbox::mark_some(t),
                ticked => checkbox::mark(ticked == Ticked::All, false, t),
            })
            .child(div().flex_1().min_w_0().truncate().child(label))
            .into_any_element()
    }

    fn line(&self, i: usize, line: &CheckLine, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let on_only = self.lit == Some(At::Only(i));
        let on_bell = self.lit == Some(At::Bell(i));
        let lit = self.lit.and_then(At::line) == Some(i);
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
        let caret = line.open.map(|open| {
            let (icon, says) = match open {
                true => (icons::caret_down(), "Hide"),
                false => (icons::caret_right(), "Show"),
            };
            div()
                .id(("caret", i))
                .aria_label(format!("{says} what's in {}", line.label))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(size::ICON)
                .h_full()
                .text_color(color(t.text_secondary))
                .hover(|s| s.text_color(color(t.text_strong)))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(Checked::Open(i));
                }))
                .child(icon.size(size::CARET))
        });
        let bell = line.bell.as_ref().map(|bell| {
            // Where there's an alert it's lit.
            let (icon, ink) = match bell.on {
                true => (icons::ALERTS, t.primary),
                false => (icons::NO_ALERTS, t.text_secondary),
            };
            div()
                .id(("bell", i))
                .role(Role::MenuItem)
                .aria_label(format!("{}: {}", bell.does, line.label))
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(size::ICON)
                .h_full()
                .text_color(color(ink))
                .hover(|s| s.text_color(color(t.text_strong)))
                .when(on_bell, |d| {
                    d.text_color(color(t.text_strong))
                        .aria_active_descendant()
                        .child(frame::edge_ring(color(t.border_primary)))
                })
                .on_click(cx.listener(move |list, _, _, cx| {
                    cx.stop_propagation();
                    list.pick(At::Bell(i), cx);
                }))
                .tip(bell.does.clone())
                .child(Icon::new(icon).size(size::ICON))
        });
        div()
            .id(("line", i))
            .role(Role::MenuItemCheckBox)
            .when_some(line.open, |d, open| d.aria_expanded(open))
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
            .when(line.inset, |d| {
                // Farther than the caret of the line it's under.
                let carets = self.lines().any(|line| line.open.is_some());
                let steps = if carets { 2. } else { 1. };
                d.pl(size::S12 + (size::ICON + size::S8) * steps)
            })
            .cursor_pointer()
            .text_size(text::BODY)
            .text_color(color(t.text))
            .when(lit && !on_only && !on_bell, |d| d.aria_active_descendant())
            .when(lit, |d| {
                d.bg(color(if pressed { t.pressed } else { t.hover }))
                    .text_color(color(t.text_strong))
            })
            .active(|s| s.bg(color(t.pressed)))
            .on_mouse_move(
                cx.listener(move |list, _: &MouseMoveEvent, _, cx| list.light(At::Line(i), cx)),
            )
            .on_click(cx.listener(move |list, _, _, cx| list.pick(At::Line(i), cx)))
            .children(caret)
            .child(match line.partly && !line.on {
                true => checkbox::mark_some(t),
                false => checkbox::mark(line.on, false, t),
            })
            .when_some(line.icon.clone().filter(|_| !line.inset), |d, icon| {
                let ink = color(t.text_secondary);
                d.child(match line.picture.clone() {
                    None => icon
                        .size(size::ICON)
                        .flex_none()
                        .text_color(ink)
                        .into_any_element(),
                    there => picture(there, size::POPUP_PICTURE, icon, ink).into_any_element(),
                })
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Truncated::new(("label", i), line.label.clone())),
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
            .children(bell)
            .into_any_element()
    }
}

/// Where a list of this width starts, from the left of its field, and how wide
/// it is: it ends with the field, or else starts with it, as the window has
/// the room.
fn beside(field: (Pixels, Pixels), window: (Pixels, Pixels), wide: Pixels) -> (Pixels, Pixels) {
    let wide = wide.min(window.1 - window.0);
    let start = match field.1 - wide {
        start if start >= window.0 => start,
        _ => field.0,
    };
    (start.min(window.1 - wide) - field.0, wide)
}

fn heads_row(boxes: &SharedString, bells: &SharedString, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .justify_between()
        .items_center()
        .h(size::TABLE_ROW)
        .pl(size::S12)
        .pr(size::S16)
        .text_size(text::DETAIL)
        .text_color(color(t.text_secondary))
        .child(boxes.clone())
        .child(bells.clone())
        .into_any_element()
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

/// Where the keys go from `at`: around the ends, with the line for `all`
/// first and the `link` last, if they're there.
fn step(at: Option<At>, down: bool, lines: usize, (all, link): (bool, bool)) -> At {
    let first = usize::from(all);
    let count = (first + lines + usize::from(link)).max(1);
    let now = at.map(|at| match at {
        At::All => 0,
        At::Link => count - 1,
        At::Line(i) | At::Only(i) | At::Bell(i) => first + i,
    });
    let to = match (now, down) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(i), true) => (i + 1) % count,
        (Some(i), false) => i.checked_sub(1).unwrap_or(count - 1),
    };
    match to {
        0 if all => At::All,
        to if link && to == count - 1 => At::Link,
        to => At::Line(to - first),
    }
}

impl Render for CheckList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let enabled = !self.disabled;
        let focused = window.is_window_active() && self.focus.is_focused(window);
        let border = match (enabled, self.open || focused) {
            (false, _) => t.text_disabled,
            (true, true) => t.border_primary,
            (true, false) => t.border_field,
        };
        let (ink, aside) = match enabled {
            true => (t.text, t.text_secondary),
            false => (t.text_disabled, t.text_disabled),
        };
        let arrow = icons::caret_down()
            .size(size::CARET)
            .text_color(color(aside));
        let list = self.open.then(|| deferred(self.list(window, &t, cx)));
        let (view, place) = (cx.entity_id(), self.place.clone());
        let measure = canvas(
            move |bounds, _, cx| {
                if place.replace(bounds) != bounds {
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
            .when(enabled, |d| {
                d.track_focus(&self.focus)
                    .on_key_down(cx.listener(|list, ev, _, cx| list.key(ev, cx)))
                    .on_key_up(cx.listener(|list, ev, _, cx| list.key_up(ev, cx)))
            })
            .child(
                div()
                    .id("press")
                    .relative()
                    .flex()
                    .items_center()
                    .h(size::CONTROL)
                    .w_full()
                    .when(enabled, |d| d.cursor_pointer())
                    .hover(|s| s)
                    .text_size(text::BODY)
                    .text_color(color(ink))
                    .child(
                        frame::backdrop(
                            Cut::BottomRight,
                            Some(color(t.surface_sunken)),
                            enabled.then(|| color(t.hover)),
                            enabled.then(|| color(t.pressed)),
                            color(border),
                        )
                        .held(self.held && !self.open),
                    )
                    .on_hover(cx.listener(|list, on: &bool, _, _| list.on_field = *on))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|list, _, window, cx| {
                            if list.disabled {
                                return;
                            }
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
    fn the_list_stays_in_the_window() {
        let at = |field: (f32, f32), window: f32| {
            let field = (gpui::px(field.0), gpui::px(field.1));
            let (left, wide) = beside(field, (gpui::px(8.), gpui::px(window)), gpui::px(340.));
            (f32::from(left), f32::from(wide))
        };
        assert_eq!(at((400., 600.), 900.), (-140., 340.));
        assert_eq!(at((12., 206.), 412.), (0., 340.));
        assert_eq!(at((212., 406.), 412.), (-146., 340.));
        assert_eq!(at((100., 206.), 412.), (-28., 340.));
        assert_eq!(at((12., 150.), 300.), (-4., 292.));
    }

    #[test]
    fn the_keys_go_around_with_the_link_last() {
        assert_eq!(step(None, true, 2, (false, true)), At::Line(0));
        assert_eq!(step(Some(At::Line(0)), true, 2, (false, true)), At::Line(1));
        assert_eq!(step(Some(At::Only(1)), true, 2, (false, true)), At::Link);
        assert_eq!(step(Some(At::Link), true, 2, (false, true)), At::Line(0));
        assert_eq!(step(Some(At::Line(0)), false, 2, (false, true)), At::Link);
        assert_eq!(step(None, false, 2, (false, true)), At::Link);
        assert_eq!(step(None, true, 0, (false, true)), At::Link);
        assert_eq!(step(Some(At::Bell(0)), true, 2, (false, true)), At::Line(1));
        // Without one.
        assert_eq!(
            step(Some(At::Line(1)), true, 2, (false, false)),
            At::Line(0)
        );
        assert_eq!(
            step(Some(At::Line(0)), false, 2, (false, false)),
            At::Line(1)
        );
        // With one for all.
        let both = (true, true);
        assert_eq!(step(None, true, 2, both), At::All);
        assert_eq!(step(Some(At::All), true, 2, both), At::Line(0));
        assert_eq!(step(Some(At::Only(0)), false, 2, both), At::All);
        assert_eq!(step(Some(At::Line(1)), true, 2, both), At::Link);
        assert_eq!(step(Some(At::All), false, 2, both), At::Link);
        assert_eq!(step(Some(At::Line(1)), true, 2, (true, false)), At::All);
    }

    #[test]
    fn the_first_line_says_whether_all_are_on() {
        let of = |lines: &[(bool, bool)]| Ticked::of(lines.iter().copied());
        assert_eq!(of(&[(true, false), (true, false)]), Ticked::All);
        assert_eq!(of(&[(true, false), (false, false)]), Ticked::Some);
        assert_eq!(of(&[(false, true), (false, false)]), Ticked::Some);
        assert_eq!(of(&[(false, false), (false, false)]), Ticked::None);
    }
}
