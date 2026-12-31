//! The button that lists the intel, on the map (docs/design.md, Map): it
//! opens the list of systems on a click, and moves where it's dragged, as
//! the dock's icons do. A drag starts 4 px from where the button went down;
//! letting go leaves it there, the right button or Escape puts it back. It
//! keeps to a corner of the map, so that it stays in its place when the
//! window changes size, and inside the map, off the legend and the buttons
//! at the bottom right.
//!
//! It's a view of its own: while it's dragged nothing else is drawn
//! again, neither the names nor the list.
//!
//! Inspired by Rift's movable overlay, which keeps what's moved inside its
//! window whatever size that has.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    div, point, prelude::*, px, Context, CursorStyle, Entity, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, WeakEntity,
    Window,
};

use super::super::Map;
use super::MapView;
use crate::config::{Corner, FeedAt};
use crate::map::popup::{overlaps, Area, XY};
use crate::panel::chrome::{over_corner, say_news};
use crate::panel::kit::frame::{self, Cut};
use crate::panel::kit::{icons, Button, ContextMenu, MenuItem};
use crate::panel::screens::intel_window;
use crate::panel::theme::{color, size, tokens};

/// How big it is.
pub const SIDE: f32 = 32.0;
/// How far it keeps from the map's edges: its count and its focus ring
/// stick out of it.
const EDGE: f32 = 8.0;
/// Where it is at first: where the list was.
pub const HOME: FeedAt = FeedAt {
    corner: Corner::TopRight,
    x: 12,
    y: 12,
};
/// Between it and its list, and what it keeps off.
const GAP: f32 = 4.0;
/// A press that moves less than this is a click, in pixels.
const DRAG: f32 = 4.0;

/// Its top left corner on a map of `size`, inside it.
pub fn top_left(at: FeedAt, (w, h): XY) -> XY {
    let (x, y) = (at.x as f32, at.y as f32);
    let (right, bottom) = (w - SIDE - x, h - SIDE - y);
    let at = match at.corner {
        Corner::TopLeft => (x, y),
        Corner::TopRight => (right, y),
        Corner::BottomLeft => (x, bottom),
        Corner::BottomRight => (right, bottom),
    };
    inside(at, (w, h))
}

fn inside((x, y): XY, (w, h): XY) -> XY {
    (
        x.min(w - SIDE - EDGE).max(EDGE),
        y.min(h - SIDE - EDGE).max(EDGE),
    )
}

/// Where it was dropped, from the corner nearest to it.
pub fn kept((x, y): XY, (w, h): XY) -> FeedAt {
    let (right, bottom) = (is_right(x, w), is_bottom(y, h));
    let corner = match (right, bottom) {
        (false, false) => Corner::TopLeft,
        (true, false) => Corner::TopRight,
        (false, true) => Corner::BottomLeft,
        (true, true) => Corner::BottomRight,
    };
    let from = |near: f32| near.max(0.0).round() as u32;
    FeedAt {
        corner,
        x: from(if right { w - SIDE - x } else { x }),
        y: from(if bottom { h - SIDE - y } else { y }),
    }
}

fn is_right(x: f32, w: f32) -> bool {
    x + SIDE / 2.0 > w / 2.0
}

fn is_bottom(y: f32, h: f32) -> bool {
    y + SIDE / 2.0 > h / 2.0
}

fn area((x, y): XY) -> Area {
    ((x, y), (x + SIDE, y + SIDE))
}

/// Where it's drawn at `at`, with its count, which sticks out at the top
/// right.
pub fn drawn((x, y): XY) -> Area {
    ((x, y - GAP), (x + SIDE + 2.0 * GAP, y + SIDE))
}

/// Off what it mustn't go over: the nearest place beside them, inside the
/// map, if it's on one.
pub fn off(at: XY, size: XY, blocked: &[Area]) -> XY {
    let grow = |((l, t), (r, b)): Area| ((l - GAP, t - GAP), (r + GAP, b + GAP));
    let free = |p: XY| blocked.iter().all(|&b| !overlaps(area(p), grow(b)));
    let at = inside(at, size);
    if free(at) {
        return at;
    }
    let beside = blocked.iter().flat_map(|&((l, t), (r, b))| {
        [
            (at.0, t - GAP - SIDE),
            (at.0, b + GAP),
            (l - GAP - SIDE, at.1),
            (r + GAP, at.1),
        ]
    });
    let far = |p: &XY| (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2);
    let beside = beside.map(|p| inside(p, size)).filter(|&p| free(p));
    beside
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or(at)
}

/// Where its list goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opens {
    /// Its left side.
    pub left: f32,
    /// Below the button, in the top half of the map; above it in the
    /// bottom half.
    pub down: bool,
    /// Its top when it goes down, else its bottom.
    pub edge: f32,
    /// How high it can be.
    pub most: f32,
    /// On the left half of the map, its left side lined up with the
    /// button's; else its right side.
    pub on_left: bool,
}

/// Where it is, from the map's corner: in its corner, off the legend and
/// the buttons, which can come after it was put there.
pub fn place(at: FeedAt, size: XY, blocked: &[Area]) -> XY {
    off(top_left(at, size), size, blocked)
}

/// Where a list `wide` opens by the button at `at`, no lower than `floor`
/// when it goes down.
pub fn opens((x, y): XY, (w, h): XY, wide: f32, floor: f32) -> Opens {
    let on_left = !is_right(x, w);
    let left = if on_left { x } else { x + SIDE - wide };
    let left = left.min(w - EDGE - wide).max(EDGE.min(w - wide).max(0.0));
    let down = !is_bottom(y, h);
    let (edge, most) = match down {
        true => (y + SIDE + GAP, floor.min(h - EDGE) - (y + SIDE + GAP)),
        false => (y - GAP, y - GAP - EDGE),
    };
    Opens {
        left,
        down,
        edge,
        most: most.max(0.0),
        on_left,
    }
}

/// Where something was drawn last, from the map's corner.
pub type Drawn = Rc<Cell<Option<Area>>>;

/// Where the legend was drawn last. It's measured also while the map leaves
/// it no room, as another one may; nothing keeps off it then.
#[derive(Clone, Default)]
pub struct LegendAt {
    pub measured: Drawn,
    pub no_room: Rc<Cell<bool>>,
}

impl LegendAt {
    pub fn get(&self) -> Option<Area> {
        self.measured.get().filter(|_| !self.no_room.get())
    }
}

/// A press on it, while the button is held.
struct Press {
    /// Where the pointer went down, in the window.
    from: Point<Pixels>,
    /// Where the button was then, and is now, from the map's corner.
    start: XY,
    now: XY,
    /// It moved far enough to be a drag.
    moving: bool,
}

pub struct FeedButton {
    state: Entity<Map>,
    view: WeakEntity<MapView>,
    press: Option<Press>,
    menu: Entity<ContextMenu>,
    focus: FocusHandle,
    /// What it keeps off when it's dropped.
    legend_at: LegendAt,
    buttons_at: Drawn,
}

impl FeedButton {
    pub fn new(
        state: Entity<Map>,
        view: WeakEntity<MapView>,
        (legend_at, buttons_at): (LegendAt, Drawn),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        cx.observe(&menu, |_, _, cx| cx.notify()).detach();
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        FeedButton {
            state,
            view,
            press: None,
            menu,
            focus: cx.focus_handle().tab_stop(true),
            legend_at,
            buttons_at,
        }
    }

    /// It's held down, maybe dragged.
    pub fn is_held(&self) -> bool {
        self.press.is_some()
    }

    /// Put it back where it was before the drag.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.press.take().is_some() {
            cx.notify();
        }
    }

    fn size(&self, cx: &gpui::App) -> XY {
        self.state.read(cx).lens.borrow().size
    }

    /// Where it is, from the map's corner.
    fn at(&self, cx: &gpui::App) -> XY {
        let map = self.state.read(cx);
        let at = map.settings.feed_at.unwrap_or(HOME);
        place(at, self.size(cx), &self.blocked())
    }

    fn blocked(&self) -> Vec<Area> {
        (self.legend_at.get().into_iter())
            .chain(self.buttons_at.get())
            .collect()
    }

    fn down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Not the map's: it would move under it. Its keys: Escape puts it
        // back.
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        let at = self.at(cx);
        self.press = Some(Press {
            from: ev.position,
            start: at,
            now: at,
            moving: false,
        });
        cx.notify();
    }

    fn moved(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Let go where we weren't told, outside the window or as the
        // desktop took the pointer: back where it was.
        if self.press.is_some() && ev.pressed_button != Some(MouseButton::Left) {
            return self.cancel(cx);
        }
        let size = self.size(cx);
        let Some(press) = &mut self.press else { return };
        let (dx, dy) = (ev.position.x - press.from.x, ev.position.y - press.from.y);
        let (dx, dy) = (f32::from(dx), f32::from(dy));
        if !press.moving && dx.hypot(dy) < DRAG {
            return;
        }
        press.moving = true;
        press.now = inside((press.start.0 + dx, press.start.1 + dy), size);
        cx.stop_propagation();
        cx.notify();
    }

    /// Let go: a drag leaves it there; a click is the button's.
    fn up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = self.press.take() else {
            return;
        };
        cx.notify();
        if !press.moving {
            return;
        }
        let size = self.size(cx);
        let at = off(press.now, size, &self.blocked());
        let kept = Some(kept(at, size)).filter(|&k| k != HOME);
        self.state.update(cx, |map, cx| map.set_feed_at(kept, cx));
    }

    fn right(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.press.is_some() {
            self.cancel(cx);
        } else {
            self.open_menu(ev.position, None, window, cx);
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &ev.keystroke;
        if keys.key == "escape" && self.press.is_some() {
            cx.stop_propagation();
            self.cancel(cx);
        } else if keys.key == "menu" || (keys.key == "f10" && keys.modifiers.shift) {
            cx.stop_propagation();
            let (x, y) = self.at(cx);
            let origin = self.state.read(cx).lens.borrow().origin;
            let at = point(px(origin.0 + x), px(origin.1 + y + SIDE));
            self.open_menu(at, Some(px(SIDE)), window, cx);
        }
    }

    /// Its corners, and back to where it was at first.
    fn open_menu(
        &mut self,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.state.read(cx).settings.feed_at;
        let (size, blocked) = (self.size(cx), self.blocked());
        let to = |at: Option<FeedAt>| {
            let state = self.state.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |map, cx| map.set_feed_at(at, cx));
            }
        };
        // Where it stays, off the buttons there: it mustn't move as they
        // do when the list opens.
        let in_corner = |label, corner| {
            let at = place(FeedAt { corner, ..HOME }, size, &blocked);
            MenuItem::new(label, to(Some(kept(at, size)).filter(|&a| a != HOME)))
        };
        let groups = vec![
            vec![
                in_corner("Top Left", Corner::TopLeft),
                in_corner("Top Right", Corner::TopRight),
                in_corner("Bottom Left", Corner::BottomLeft),
                in_corner("Bottom Right", Corner::BottomRight),
            ],
            vec![MenuItem::new("Reset Position", to(None)).disabled(now.is_none())],
        ];
        self.menu
            .update(cx, |menu, cx| menu.open(groups, at, by_key, window, cx));
    }

    fn click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let listing = self.state.read(cx).listing;
        let _ = (self.view).update(cx, |view, cx| view.show_list(!listing, window, cx));
    }
}

impl Render for FeedButton {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let map = self.state.read(cx);
        let (listing, news) = (map.listing, intel_window::news(&map.shared, 1, cx));
        let moving = self.press.as_ref().filter(|p| p.moving).map(|p| p.now);
        let (x, y) = moving.unwrap_or_else(|| self.at(cx));
        let label = if listing {
            "Hide Intel List"
        } else {
            "Show Intel List"
        };
        let said = say_news(label, news);
        let body = match moving {
            // Under the pointer, on `primary-hover` as the dock's icons.
            // Still focused, for Escape to put it back.
            Some(_) => div()
                .id("intel-list")
                .track_focus(&self.focus)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .size(px(SIDE))
                .text_color(color(t.text_strong))
                .child(frame::backdrop(
                    Cut::default(),
                    Some(color(t.primary_hover)),
                    None,
                    None,
                    color(t.border_primary),
                ))
                .child(icons::history().size(size::ICON))
                .into_any_element(),
            None => Button::icon_only("intel-list", icons::history(), label)
                .accessibility_label(format!("{said}, Shift+F10 to move it"))
                .tip(format!("{said}\nDrag to move it, right click for more"))
                .selected(listing || self.menu.read(cx).is_open())
                .focus(&self.focus)
                .on_click(cx.listener(|this, _, window, cx| this.click(window, cx)))
                .into_any_element(),
        };
        let button = div()
            .id("intel-list-at")
            .absolute()
            .left(px(x))
            .top(px(y))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right))
            .on_key_down(cx.listener(Self::key))
            .child(over_corner(body, news, &t));
        let held = self.press.is_some();
        div()
            .id("intel-list-drag")
            .absolute()
            .inset_0()
            // The map hears nothing while it's held.
            .when(held, |d| {
                let cursor = match moving {
                    Some(_) => CursorStyle::ClosedHand,
                    None => CursorStyle::PointingHand,
                };
                d.occlude()
                    .cursor(cursor)
                    .on_mouse_move(cx.listener(Self::moved))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::up))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(Self::up))
                    .on_mouse_down(MouseButton::Right, cx.listener(Self::right))
            })
            .child(button)
            .child(self.menu.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: XY = (1000.0, 700.0);

    #[test]
    fn its_sizes_are_the_themes() {
        use crate::panel::theme::size;
        assert_eq!(SIDE, f32::from(size::CONTROL));
        assert_eq!(EDGE, f32::from(size::S8));
        assert_eq!(GAP, f32::from(size::S4));
        assert_eq!(
            (HOME.x as f32, HOME.y as f32),
            (f32::from(size::S12), f32::from(size::S12))
        );
    }

    #[test]
    fn keeps_to_its_corner_and_inside_the_map() {
        assert_eq!(top_left(HOME, MAP), (1000.0 - 32.0 - 12.0, 12.0));
        let low = FeedAt {
            corner: Corner::BottomLeft,
            x: 20,
            y: 30,
        };
        assert_eq!(top_left(low, MAP), (20.0, 700.0 - 32.0 - 30.0));
        // A smaller window: it stays in its corner.
        assert_eq!(top_left(low, (400.0, 300.0)), (20.0, 300.0 - 32.0 - 30.0));
        // Too small for where it was: pushed back inside.
        let far = FeedAt { x: 990, ..HOME };
        assert_eq!(top_left(far, MAP), (8.0, 12.0));
        // And what's kept is where it was dropped, from the nearest corner.
        for at in [(100.0, 50.0), (800.0, 600.0), (20.0, 640.0), (900.0, 30.0)] {
            assert_eq!(top_left(kept(at, MAP), MAP), at);
        }
        assert_eq!(kept((100.0, 600.0), MAP).corner, Corner::BottomLeft);
    }

    #[test]
    fn slides_off_the_legend_to_the_nearest_free_place() {
        let legend = ((8.0, 500.0), (300.0, 692.0));
        // Dropped on it, near its top: above it.
        let at = off((100.0, 520.0), MAP, &[legend]);
        assert_eq!(at, (100.0, 500.0 - 4.0 - 32.0));
        // Near its right side: beside it.
        assert_eq!(off((280.0, 650.0), MAP, &[legend]), (304.0, 650.0));
        // Elsewhere, where it was.
        assert_eq!(off((500.0, 300.0), MAP, &[legend]), (500.0, 300.0));
        // Never out of the map.
        assert_eq!(off((-50.0, 2000.0), MAP, &[]), (8.0, 700.0 - 32.0 - 8.0));
    }

    #[test]
    fn its_list_opens_on_the_side_with_room() {
        let wide = 320.0;
        // At the top right: below it, right sides lined up.
        let o = opens(top_left(HOME, MAP), MAP, wide, 700.0);
        assert!(o.down && !o.on_left);
        assert_eq!((o.left, o.edge), (956.0 + 32.0 - 320.0, 12.0 + 32.0 + 4.0));
        assert_eq!(o.most, 700.0 - 8.0 - 48.0);
        // At the bottom left: above it, left sides lined up.
        let o = opens((20.0, 600.0), MAP, wide, 700.0);
        assert!(!o.down && o.on_left);
        assert_eq!((o.left, o.edge, o.most), (20.0, 596.0, 588.0));
        // Going down, it stops above what's below it on its side.
        assert_eq!(opens((20.0, 20.0), MAP, wide, 500.0).most, 500.0 - 56.0);
        // Never out of the map.
        assert_eq!(
            opens((560.0, 20.0), (600.0, 400.0), wide, 400.0).left,
            272.0
        );
        assert_eq!(opens((250.0, 20.0), (300.0, 400.0), wide, 400.0).left, 0.0);
    }
}
