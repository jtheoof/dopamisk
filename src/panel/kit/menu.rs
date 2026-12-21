//! Context menu (docs/design.md, Context menu): items of 22 px in groups,
//! with a column for icons, checkboxes and radio buttons, and submenus one
//! level deep. It opens at the pointer, at a row for the keyboard, or under
//! a window's `⋮`, and stays inside the window.
//!
//! The view keeps a [`ContextMenu`] entity, draws it as its last child, and
//! calls [`ContextMenu::open`] from a right click and from the row's `⋮`
//! button. A click beside it, Escape, or leaving the window closes it. The
//! arrows move in it, Right opens a submenu, Left leaves it, Enter and Space
//! pick once they come up, as a button's do: held down they'd do it again.
//! A checkbox and a radio button leave it open.

use std::rc::Rc;

use gpui::{
    anchored, deferred, div, point, prelude::*, size as area, AnyElement, App, Bounds, Context,
    FocusHandle, IntoElement, KeyDownEvent, KeyUpEvent, MouseMoveEvent, Pixels, Point, Render,
    Role, SharedString, Size, Subscription, Toggled, Window,
};
use gpui_component::{window_paddings, Icon};

use super::{checkbox, frame, icons, radio};
use crate::panel::theme::{self, color, size, text, tokens};
use crate::panel::tokens::Tokens;

type Pick = Rc<dyn Fn(&mut Window, &mut App)>;
type Switch = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct MenuItem {
    label: SharedString,
    /// What a screen reader says first: what's chosen with it.
    of: Option<SharedString>,
    icon: Option<Icon>,
    does: Does,
}

#[derive(Clone)]
enum Does {
    /// Nothing now: it's shown as disabled.
    Nothing,
    Pick(Pick),
    /// Whether it's checked, and what to call with the new value.
    Check(bool, Switch),
    /// Whether it's the one chosen of those in its group.
    Choose(bool, Pick),
    Open(Vec<MenuItem>),
}

impl MenuItem {
    /// `label` in Title Case.
    pub fn new(
        label: impl Into<SharedString>,
        pick: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        MenuItem {
            label: label.into(),
            of: None,
            icon: None,
            does: Does::Pick(Rc::new(pick)),
        }
    }

    /// A checkbox, which leaves the menu open. `switch` gets the new value.
    pub fn check(
        label: impl Into<SharedString>,
        on: bool,
        switch: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        MenuItem {
            label: label.into(),
            of: None,
            icon: None,
            does: Does::Check(on, Rc::new(switch)),
        }
    }

    /// A radio button, one of those in its group, which leaves the menu
    /// open. `of` is what they choose, for screen readers.
    pub fn radio(
        of: impl Into<SharedString>,
        label: impl Into<SharedString>,
        on: bool,
        pick: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        MenuItem {
            label: label.into(),
            of: Some(of.into()),
            icon: None,
            does: Does::Choose(on, Rc::new(pick)),
        }
    }

    /// What makes a window's rows smaller, or as they were. `switch` gets
    /// the new value.
    pub fn compact_mode(on: bool, switch: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        let (label, icon) = match on {
            true => ("Disable Compact Mode", icons::NOT_COMPACT),
            false => ("Enable Compact Mode", icons::COMPACT),
        };
        MenuItem::new(label, move |window, cx| switch(!on, window, cx)).icon(icon)
    }

    /// One that opens others beside it.
    pub fn submenu(label: impl Into<SharedString>, items: Vec<MenuItem>) -> Self {
        MenuItem {
            label: label.into(),
            of: None,
            icon: None,
            does: Does::Open(items),
        }
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        if disabled {
            self.does = Does::Nothing;
        }
        self
    }

    fn inside(&self) -> &[MenuItem] {
        match &self.does {
            Does::Open(items) => items,
            _ => &[],
        }
    }

    fn height(&self) -> Pixels {
        match self.does {
            Does::Check(..) | Does::Choose(..) => size::MENU_CHECK,
            _ => size::MENU_ITEM,
        }
    }
}

/// A menu's groups, with a line between them.
pub type Groups = Vec<Vec<MenuItem>>;

struct Open {
    groups: Groups,
    at: Point<Pixels>,
    /// How much higher it ends when it goes up from there: not over the row
    /// it's for.
    row: Pixels,
    /// With no room at its right it moves left, not to the other side.
    slides: bool,
    /// The item pointed at, or chosen with the keys, counted over all groups.
    lit: Option<usize>,
    /// The submenu that's open, by its item, and what's lit in it.
    sub: Option<(usize, Option<usize>)>,
    /// Enter or Space went down in it, and hasn't come up.
    held: bool,
    /// Where the pointer was a few pixels ago: which way it goes.
    came_from: Point<Pixels>,
    /// What had the keyboard.
    before: Option<FocusHandle>,
}

impl Open {
    fn items(&self) -> Vec<&MenuItem> {
        self.groups.iter().flatten().collect()
    }

    /// Check an item, uncheck it, or choose it over the others of its group:
    /// what to call then, if that changes something.
    fn switch(&mut self, item: usize, in_sub: bool) -> Option<Pick> {
        let mut at = item;
        let group = match self.sub.filter(|_| in_sub) {
            Some((of, _)) => match &mut self.groups.iter_mut().flatten().nth(of)?.does {
                Does::Open(items) => items,
                _ => return None,
            },
            None => self.groups.iter_mut().find(|group| {
                let here = at < group.len();
                if !here {
                    at -= group.len();
                }
                here
            })?,
        };
        match &mut group.get_mut(at)?.does {
            Does::Check(on, switch) => {
                *on = !*on;
                let (on, switch) = (*on, switch.clone());
                Some(Rc::new(move |window, cx| switch(on, window, cx)))
            }
            Does::Choose(false, pick) => {
                let pick = pick.clone();
                for (i, item) in group.iter_mut().enumerate() {
                    if let Does::Choose(on, _) = &mut item.does {
                        *on = i == at;
                    }
                }
                Some(pick)
            }
            _ => None,
        }
    }

    /// Where the menu is, and the submenu that's open.
    fn places(&self, window: &Window, cx: &App) -> (Bounds<Pixels>, Option<Bounds<Pixels>>) {
        // Not over the shadow around the window.
        let around = window_paddings(window);
        let corner = point(around.left, around.top);
        let room = content_size(window);
        let menu = measure(&self.groups, window, cx);
        let mut at = self.at - corner;
        if self.slides {
            at.x = at.x.min(room.width - menu.width);
        }
        let menu = fit(at, self.row, menu, room);
        let sub = self.sub.and_then(|(of, _)| {
            let inside = [self.items().get(of)?.inside().to_vec()];
            let item = top_of(&self.groups, of, menu);
            Some(beside(menu, item, measure(&inside, window, cx), room))
        });
        let place = |menu: Bounds<Pixels>| Bounds::new(menu.origin + corner, menu.size);
        (place(menu), sub.map(place))
    }
}

pub struct ContextMenu {
    open: Option<Open>,
    focus: FocusHandle,
    _active: Subscription,
}

impl ContextMenu {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        ContextMenu {
            open: None,
            focus: cx.focus_handle(),
            _active: cx.observe_window_activation(window, |menu, window, cx| {
                if !window.is_window_active() {
                    menu.close(window, cx);
                }
            }),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Open it at `at` in the window. `by_key`: with its first item lit,
    /// under a row this high.
    pub fn open(
        &mut self,
        groups: Groups,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show(groups, at, by_key, false, window, cx);
    }

    /// Open a window's menu, from its `⋮` with its middle at `middle`.
    /// `by_key`: with its first item lit.
    pub fn open_for_window(
        &mut self,
        groups: Groups,
        middle: Point<Pixels>,
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = middle + point(-size::WINDOW_MENU_LEFT, size::WINDOW_MENU_DOWN);
        let by_key = by_key.then_some(Pixels::ZERO);
        self.show(groups, at, by_key, true, window, cx);
    }

    fn show(
        &mut self,
        groups: Groups,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        slides: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups: Groups = groups.into_iter().filter(|g| !g.is_empty()).collect();
        if groups.is_empty() {
            return;
        }
        let before = match self.open.take() {
            Some(open) => open.before,
            None => window.focused(cx),
        };
        let mut open = Open {
            groups,
            at,
            row: by_key.unwrap_or_default(),
            slides,
            lit: None,
            sub: None,
            held: false,
            came_from: at,
            before,
        };
        if by_key.is_some() {
            open.lit = step(&open.items(), None, true);
        }
        self.open = Some(open);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.open.take() {
            // Unless what was picked took it.
            if self.focus.is_focused(window) {
                if let Some(before) = open.before {
                    before.focus(window, cx);
                }
            }
            cx.notify();
        }
    }

    /// `item` of the menu, or of the submenu that's open, was clicked.
    fn pick(&mut self, item: usize, in_sub: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        let does = {
            let items = open.items();
            let of = match open.sub.filter(|_| in_sub) {
                Some((of, _)) => items.get(of).and_then(|i| i.inside().get(item)),
                None => items.get(item).copied(),
            };
            of.map(|i| i.does.clone())
        };
        match does {
            Some(Does::Pick(pick)) => {
                self.close(window, cx);
                // It may want to change the view this is being called from.
                window.defer(cx, move |window, cx| pick(window, cx));
            }
            Some(Does::Check(..) | Does::Choose(..)) => {
                if let Some(pick) = open.switch(item, in_sub) {
                    window.defer(cx, move |window, cx| pick(window, cx));
                    cx.notify();
                }
            }
            Some(Does::Open(_)) => {
                open.sub = Some((item, None));
                cx.notify();
            }
            Some(Does::Nothing) | None => {}
        }
    }

    /// The pointer moved to `at`, over an item.
    fn point(
        &mut self,
        item: usize,
        in_sub: bool,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &mut self.open else { return };
        let was = (open.lit, open.sub);
        let from = open.came_from;
        let far = (at - from).magnitude() >= f64::from(size::S4);
        if far {
            open.came_from = at;
        }
        // On its way to the submenu it goes over the items between, which
        // would put another in its place.
        let on_its_way = || {
            let (_, sub) = open.places(window, cx);
            !far || sub.is_some_and(|sub| leads_to(from, at, sub))
        };
        match open.sub {
            Some((of, _)) if in_sub => open.sub = Some((of, Some(item))),
            Some((of, _)) if of == item => {
                open.lit = Some(item);
                open.sub = Some((of, None));
            }
            Some(_) if on_its_way() => {}
            _ => {
                let items = open.items();
                let opens = items.get(item).is_some_and(|i| !i.inside().is_empty());
                open.lit = Some(item);
                open.sub = opens.then_some((item, None));
            }
        }
        if was != (open.lit, open.sub) {
            cx.notify();
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        // Nothing under the menu hears of any key.
        cx.stop_propagation();
        let presses = frame::is_press(ev);
        if !presses || !ev.is_held {
            open.held = presses;
        }
        let items = open.items();
        let inside = open.sub.and_then(|(of, _)| items.get(of));
        let inside: Vec<&MenuItem> = inside.map_or(&[][..], |i| i.inside()).iter().collect();
        match ev.keystroke.key.as_str() {
            key @ ("down" | "up") => {
                let down = key == "down";
                // In the submenu once something is lit there.
                match open.sub {
                    Some((of, Some(lit))) => {
                        let to = step(&inside, Some(lit), down);
                        open.sub = Some((of, to));
                    }
                    _ => {
                        open.lit = step(&items, open.lit, down);
                        open.sub = None;
                    }
                }
            }
            "right" => {
                let opens = open.lit.filter(|i| !items[*i].inside().is_empty());
                if let Some(of) = opens {
                    let inside: Vec<&MenuItem> = items[of].inside().iter().collect();
                    open.sub = Some((of, step(&inside, None, true)));
                }
            }
            "left" => open.sub = None,
            "escape" if open.sub.is_some_and(|(_, lit)| lit.is_some()) => open.sub = None,
            "escape" | "tab" => return self.close(window, cx),
            // What's lit shows that it's pressed.
            _ => {}
        }
        cx.notify();
    }

    fn key_up(&mut self, ev: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        cx.stop_propagation();
        // Not an arrow that's let go of later.
        let ours = matches!(ev.keystroke.key.as_str(), "enter" | "space");
        if !ours || !std::mem::take(&mut open.held) {
            return;
        }
        cx.notify();
        match (open.sub, open.lit) {
            (Some((_, Some(lit))), _) => self.pick(lit, true, window, cx),
            (_, Some(lit)) => {
                let items = open.items();
                let inside: Vec<&MenuItem> = items[lit].inside().iter().collect();
                match inside.is_empty() {
                    true => self.pick(lit, false, window, cx),
                    false => open.sub = Some((lit, step(&inside, None, true))),
                }
            }
            _ => {}
        }
    }

    /// A box of items, at `at`. `first`: the count of those before it is 0.
    fn panel(
        &self,
        groups: &[Vec<MenuItem>],
        bounds: Bounds<Pixels>,
        in_sub: bool,
        lit: Option<usize>,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut children: Vec<AnyElement> = Vec::new();
        let mut index = 0;
        for (i, group) in groups.iter().enumerate() {
            if i > 0 {
                let line = div().h(size::LINE).bg(color(t.divider));
                let line = div().px(size::MENU_PAD).py(size::MENU_LINE).child(line);
                children.push(line.into_any_element());
            }
            for item in group {
                children.push(self.item(item, index, in_sub, lit == Some(index), t, cx));
                index += 1;
            }
        }
        div()
            .id(if in_sub { "submenu" } else { "menu" })
            .role(Role::Menu)
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .occlude()
            .overflow_y_scroll()
            .py(size::MENU_PAD)
            .bg(color(t.surface_menu))
            .border_1()
            .border_color(color(t.border_popup))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            // A press between two items isn't one beside the menu.
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .children(children)
            .into_any_element()
    }

    fn item(
        &self,
        item: &MenuItem,
        index: usize,
        in_sub: bool,
        lit: bool,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled = matches!(item.does, Does::Nothing);
        let opens = !item.inside().is_empty();
        // By the keyboard, which is in the submenu once something is lit there.
        let held = self.open.as_ref().is_some_and(|open| {
            let sub_lit = open.sub.is_some_and(|(_, lit)| lit.is_some());
            open.held && lit && sub_lit == in_sub
        });
        let (role, checked) = match item.does {
            Does::Check(on, _) => (Role::MenuItemCheckBox, Some(on)),
            Does::Choose(on, _) => (Role::MenuItemRadio, Some(on)),
            _ => (Role::MenuItem, None),
        };
        let icon = match item.does {
            Does::Check(on, _) => Some(checkbox::mark(on, false, t).into_any_element()),
            Does::Choose(on, _) => Some(radio::mark(on, false, t).into_any_element()),
            _ => (item.icon.clone()).map(|i| i.size(size::ICON).into_any_element()),
        };
        let said = match &item.of {
            Some(of) => format!("{of}: {}", item.label).into(),
            None => item.label.clone(),
        };
        let icon = div()
            .flex()
            .flex_none()
            .justify_center()
            .w(size::MENU_ICONS)
            .children(icon);
        div()
            .id((if in_sub { "submenu-item" } else { "menu-item" }, index))
            .role(role)
            .when_some(checked, |d, on| {
                d.aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .aria_label(said)
            .flex()
            .flex_none()
            .items_center()
            .h(item.height())
            .pr(size::S8)
            .whitespace_nowrap()
            .when(disabled, |d| d.text_color(color(t.text_disabled_label)))
            .when(lit && !disabled, |d| {
                d.bg(color(if held { t.pressed } else { t.hover }))
                    .text_color(color(t.text_strong))
            })
            .on_mouse_move(cx.listener(move |menu, ev: &MouseMoveEvent, window, cx| {
                menu.point(index, in_sub, ev.position, window, cx);
            }))
            .when(!disabled, |d| {
                d.cursor_pointer()
                    .active(|s| s.bg(color(t.pressed)))
                    .on_click(
                        cx.listener(move |menu, _, window, cx| {
                            menu.pick(index, in_sub, window, cx)
                        }),
                    )
            })
            .child(icon)
            .child(div().flex_1().child(item.label.clone()))
            .when(opens, |d| {
                d.child(Icon::new(icons::SUBMENU).size(size::ICON).flex_none())
            })
            .into_any_element()
    }
}

/// The next item from `from` that does something, around the ends.
fn step(items: &[&MenuItem], from: Option<usize>, down: bool) -> Option<usize> {
    let n = items.len();
    let start = match (from, down) {
        (Some(i), _) => i,
        (None, true) => n.checked_sub(1)?,
        (None, false) => 0,
    };
    let by = if down { 1 } else { n.checked_sub(1)? };
    (1..=n)
        .map(|i| (start + i * by) % n)
        .find(|i| !matches!(items[*i].does, Does::Nothing))
}

/// How big the window is, without the shadow around it.
pub fn content_size(window: &Window) -> Size<Pixels> {
    let (all, around) = (window.viewport_size(), window_paddings(window));
    area(
        all.width - around.left - around.right,
        all.height - around.top - around.bottom,
    )
}

/// How big a menu of these is, with its border.
fn measure(groups: &[Vec<MenuItem>], window: &Window, cx: &App) -> Size<Pixels> {
    let mut style = window.text_style();
    style.font_family = theme::font(cx);
    let widest = groups.iter().flatten().fold(Pixels::ZERO, |widest, item| {
        let run = style.to_run(item.label.len());
        let shape = window.text_system();
        let line = shape.shape_line(item.label.clone(), text::DETAIL, &[run], None);
        widest.max(line.width)
    });
    let items = (groups.iter().flatten()).fold(Pixels::ZERO, |all, i| all + i.height());
    let lines = groups.len().saturating_sub(1) as f32;
    let around = (size::MENU_PAD + size::LINE) * 2.;
    area(
        // The icons of both sides, and a little more for rounding.
        (widest + size::MENU_ICONS * 2.).ceil(),
        items + (size::MENU_LINE * 2. + size::LINE) * lines + around,
    )
}

/// Where a menu of `size` goes to be whole in `window`, from a point at its
/// top left. If there's no room it's on the other side of it, and above the
/// `row` that ends there.
fn fit(at: Point<Pixels>, row: Pixels, menu: Size<Pixels>, window: Size<Pixels>) -> Bounds<Pixels> {
    let height = menu.height.min(window.height);
    let x = if at.x + menu.width <= window.width {
        at.x
    } else {
        at.x - menu.width
    };
    let x = x.min(window.width - menu.width).max(Pixels::ZERO);
    let above = at.y - row - height;
    let y = if at.y + height > window.height && above >= Pixels::ZERO {
        above
    } else {
        at.y.min(window.height - height).max(Pixels::ZERO)
    };
    Bounds::new(point(x, y), area(menu.width, height))
}

/// Where a submenu goes: right of its menu, or left of it, never over it
/// unless there's no room on either side. Its first item is beside `item`,
/// the top of the one it's of.
fn beside(
    menu: Bounds<Pixels>,
    item: Pixels,
    sub: Size<Pixels>,
    window: Size<Pixels>,
) -> Bounds<Pixels> {
    let (left, right) = (menu.left() - sub.width, menu.right() - size::LINE);
    let x = if right + sub.width <= window.width || left < Pixels::ZERO {
        right
    } else {
        left + size::LINE
    };
    let height = sub.height.min(window.height);
    let y = item - size::MENU_PAD - size::LINE;
    let y = y.min(window.height - height).max(Pixels::ZERO);
    let x = x.min(window.width - sub.width).max(Pixels::ZERO);
    Bounds::new(point(x, y), area(sub.width, height))
}

/// Whether a pointer that went from `from` to `at` gets to `menu` that way.
fn leads_to(from: Point<Pixels>, at: Point<Pixels>, menu: Bounds<Pixels>) -> bool {
    let edge = if menu.left() >= from.x {
        menu.left()
    } else {
        menu.right()
    };
    let (gone, way) = (at.x - from.x, edge - from.x);
    if gone == Pixels::ZERO || (gone > Pixels::ZERO) != (way > Pixels::ZERO) {
        return false;
    }
    let y = from.y + (at.y - from.y) * (way / gone);
    (menu.top()..=menu.bottom()).contains(&y)
}

/// The top of an item in a menu at `menu`.
fn top_of(groups: &[Vec<MenuItem>], item: usize, menu: Bounds<Pixels>) -> Pixels {
    let mut before = item;
    let mut top = menu.top() + size::LINE + size::MENU_PAD;
    for group in groups {
        let above = group.iter().take(before);
        top = above.fold(top, |top, item| top + item.height());
        if before < group.len() {
            break;
        }
        before -= group.len();
        top += size::MENU_LINE * 2. + size::LINE;
    }
    top
}

impl Render for ContextMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(open) = &self.open else {
            return div();
        };
        let t = tokens(window, cx);
        let room = window.viewport_size();
        let (bounds, there) = open.places(window, cx);
        let sub = open.sub.zip(there).and_then(|((of, lit), there)| {
            let inside = [open.items().get(of)?.inside().to_vec()];
            Some(self.panel(&inside, there, true, lit, &t, cx))
        });
        let menu = self.panel(&open.groups, bounds, false, open.lit, &t, cx);
        // What's under it hears nothing of the pointer: a press beside the
        // menu only closes it.
        let all = div()
            .id("menu-around")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(Self::key_up))
            .relative()
            .w(room.width)
            .h(room.height)
            .occlude()
            .on_any_mouse_down(cx.listener(|menu, _, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                menu.close(window, cx);
            }))
            .child(menu)
            .children(sub);
        let at = point(Pixels::ZERO, Pixels::ZERO);
        div().child(deferred(anchored().position(at).child(all)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    fn item(label: &str) -> MenuItem {
        MenuItem::new(label.to_string(), |_, _| {})
    }

    #[test]
    fn keys_go_around_and_skip_what_is_disabled() {
        let items = [item("a").disabled(true), item("b"), item("c")];
        let items: Vec<&MenuItem> = items.iter().collect();
        assert_eq!(step(&items, None, true), Some(1));
        assert_eq!(step(&items, None, false), Some(2));
        assert_eq!(step(&items, Some(2), true), Some(1));
        assert_eq!(step(&items, Some(1), false), Some(2));
        assert_eq!(step(&[], None, true), None);
        let none = item("a").disabled(true);
        assert_eq!(step(&[&none], None, true), None);
    }

    #[test]
    fn stays_in_the_window() {
        let window = area(px(400.), px(300.));
        let menu = area(px(100.), px(200.));
        let row = |x, y, row| fit(point(px(x), px(y)), px(row), menu, window).origin;
        let at = |x, y| row(x, y, 0.);
        assert_eq!(at(10., 20.), point(px(10.), px(20.)));
        // On the other side of the pointer, and above the row.
        assert_eq!(at(350., 250.), point(px(250.), px(50.)));
        assert_eq!(row(10., 250., 24.), point(px(10.), px(26.)));
        // Up as far as it takes, with no room on either side.
        assert_eq!(at(10., 150.), point(px(10.), px(100.)));
        let tall = area(px(100.), px(900.));
        let tall = fit(point(px(0.), px(50.)), px(0.), tall, window);
        assert_eq!((tall.top(), tall.size.height), (px(0.), px(300.)));
    }

    #[test]
    fn a_submenu_is_beside_its_menu() {
        let window = area(px(400.), px(300.));
        let sub = area(px(120.), px(60.));
        let menu = |x| Bounds::new(point(px(x), px(0.)), area(px(100.), px(100.)));
        let right = beside(menu(10.), px(50.), sub, window);
        assert_eq!(right.left(), menu(10.).right() - size::LINE);
        let left = beside(menu(290.), px(50.), sub, window);
        assert_eq!(left.right(), menu(290.).left() + size::LINE);
    }

    #[test]
    fn the_way_to_a_submenu_may_cross_other_items() {
        let at = |x, y| point(px(x), px(y));
        let right = Bounds::new(at(100., 0.), area(px(80.), px(70.)));
        assert!(leads_to(at(50., 10.), at(55., 14.), right));
        // Down the menu, past the submenu's end, or away from it.
        assert!(!leads_to(at(50., 10.), at(50., 15.), right));
        assert!(!leads_to(at(50., 10.), at(52., 15.), right));
        assert!(!leads_to(at(50., 10.), at(45., 12.), right));
        let left = Bounds::new(at(-80., 0.), area(px(80.), px(70.)));
        assert!(leads_to(at(50., 10.), at(45., 14.), left));
        assert!(!leads_to(at(50., 10.), at(55., 14.), left));
    }

    #[test]
    fn checkboxes_and_radio_buttons_are_switched_in_the_menu() {
        let check = |label: &str, on| MenuItem::check(label.to_string(), on, |_, _, _| {});
        let mut open = Open {
            groups: vec![
                vec![item("a")],
                vec![
                    check("b", false),
                    MenuItem::submenu("c", vec![check("d", true)]),
                ],
            ],
            at: point(px(0.), px(0.)),
            row: px(0.),
            slides: false,
            lit: None,
            sub: Some((2, None)),
            held: false,
            came_from: point(px(0.), px(0.)),
            before: None,
        };
        fn on(item: &MenuItem) -> bool {
            matches!(item.does, Does::Check(true, _) | Does::Choose(true, _))
        }
        let changes = |open: &mut Open, item, in_sub| {
            let changed = open.switch(item, in_sub).is_some();
            let top = open.items().iter().any(|i| on(i));
            let sub = open.items()[2].inside().iter().any(on);
            (changed, top, sub)
        };
        assert_eq!(changes(&mut open, 0, false), (false, false, true));
        assert_eq!(changes(&mut open, 1, false), (true, true, true));
        assert_eq!(changes(&mut open, 1, false), (true, false, true));
        assert_eq!(changes(&mut open, 0, true), (true, false, false));
        assert_eq!(changes(&mut open, 9, false), (false, false, false));
        // Only the others of its group give way, and one stays chosen.
        let radio = |label: &str, on| MenuItem::radio("Order", label.to_string(), on, |_, _| {});
        open.groups = vec![
            vec![radio("a", true), radio("b", false)],
            vec![radio("c", true), check("d", true)],
        ];
        open.sub = None;
        assert!(open.switch(1, false).is_some() && open.switch(1, false).is_none());
        let now: Vec<bool> = open.items().iter().map(|i| on(i)).collect();
        assert_eq!(now, [false, true, true, true]);
    }

    #[test]
    fn items_are_where_they_are_drawn() {
        let groups = vec![vec![item("a"), item("b")], vec![item("c")]];
        let menu = Bounds::new(point(px(0.), px(0.)), area(px(100.), px(100.)));
        let first = size::LINE + size::MENU_PAD;
        assert_eq!(top_of(&groups, 1, menu), first + size::MENU_ITEM);
        let line = size::MENU_LINE * 2. + size::LINE;
        assert_eq!(
            top_of(&groups, 2, menu),
            first + size::MENU_ITEM * 2. + line
        );
        let check = || MenuItem::check("d", true, |_, _, _| {});
        let groups = vec![vec![item("a")], vec![check(), check(), item("e")]];
        assert_eq!(
            top_of(&groups, 3, menu),
            first + size::MENU_ITEM + line + size::MENU_CHECK * 2.
        );
    }
}
