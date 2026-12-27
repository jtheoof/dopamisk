//! The preview layout, drawn: the monitors with a tile for each preview, to
//! drag, one or several; under it what's picked, those without a place, and the cycle order.
//! What it changes is [`Layout`]'s.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    div, img, point, prelude::*, px, App, Bounds, Context, CursorStyle, Div, ElementId, Entity,
    FocusHandle, Focusable, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, Pixels, Point, Render, Role, ScrollEvent, ScrollHandle, SharedString, Subscription,
    Window,
};

use super::layout::{Layout, Lens};
use crate::config::DisplayMode;
use crate::panel::kit::{
    chevrons, column, frame, icons, picture, row, set_text, Button, Checkbox, Cut, HelpIcon,
    InputEvent, InputState, Note, Radios, Section, StepAction, TextInput, Tip as _, Tone,
    Truncated,
};
use crate::panel::screens::characters::DragGhost;
use crate::panel::screens::eve_settings::picker::{face_of, face_side, want_faces};
use crate::panel::screens::landing::Landing;
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::preview_layout::{self, Monitor, Place, Rect, Spot};

/// Edges this near on the screen snap, in its pixels.
const SNAP: f32 = 8.0;
/// How far the pointer goes before a press is a drag.
const SLACK: f32 = 4.0;
/// How many previews fit in what Fit to Previews shows, at the least.
const AROUND: i32 = 2;
/// How far the wheel turns to zoom by e.
const WHEEL: f32 = 200.0;
/// How much the buttons zoom.
const STEP: f32 = 1.5;
/// How much of the canvas a preview fills at the most.
const CLOSEST: f32 = 0.6;

/// The mouse went down on a tile or a face, and didn't move yet.
struct Press {
    who: Vec<String>,
    /// Where they are, if they have a place.
    at: Option<Spot>,
    from: Point<Pixels>,
    is_face: bool,
    click: Click,
}

/// What it does if the mouse goes up without having moved.
enum Click {
    Nothing,
    /// It was picked already: pick what's under it.
    Next,
    /// It was picked with others: pick it alone.
    Only(String),
}

/// A box drawn beside the previews, to pick those it touches.
struct Band {
    from: Point<Pixels>,
    /// It moved far enough to be one.
    is_drawn: bool,
    /// Its corners, on the desktop.
    ends: (Spot, Spot),
    /// Who was picked already, and stays so.
    others: Vec<String>,
}

/// The canvas on its way along the desktop: where the mouse went down, and
/// what was shown then.
struct Pan {
    from: Point<Pixels>,
    area: Rect,
    by: f32,
}

/// One of the cycle order on its way to another place in it.
struct InOrder(usize);

/// How the desktop is drawn on the canvas.
#[derive(Clone, Copy)]
struct Scale {
    area: Rect,
    by: f32,
    /// Where the area begins, in the canvas.
    at: Point<Pixels>,
}

impl Scale {
    fn new(area: Rect, room: gpui::Size<Pixels>) -> Option<Self> {
        let (w, h) = (f32::from(room.width), f32::from(room.height));
        // Some room around it, for the edges behind a stack.
        let around = f32::from(size::S8) * 2.;
        let by = |room: f32, long: i32| (room - around) / long.max(1) as f32;
        let by = by(w, area.w).min(by(h, area.h));
        let left = |room: f32, long: i32| px((room - long as f32 * by) / 2.);
        (by > 0.).then(|| Scale {
            area,
            by,
            at: point(left(w, area.w), left(h, area.h)),
        })
    }

    fn long(&self, n: i32) -> Pixels {
        px(n as f32 * self.by)
    }

    fn x(&self, x: i32) -> Pixels {
        self.at.x + self.long(x - self.area.x)
    }

    fn y(&self, y: i32) -> Pixels {
        self.at.y + self.long(y - self.area.y)
    }

    /// Where a point of the canvas is on the desktop.
    fn back(&self, at: Point<Pixels>) -> Spot {
        let on = |n: Pixels| (f32::from(n) / self.by).round() as i32;
        (
            self.area.x + on(at.x - self.at.x),
            self.area.y + on(at.y - self.at.y),
        )
    }

    /// The middle of `r`, on the canvas.
    fn put_at(&self, r: Rect) -> Point<Pixels> {
        point(self.x(r.x + r.w / 2), self.y(r.y + r.h / 2))
    }

    fn put(&self, r: Rect) -> Div {
        div()
            .absolute()
            .left(self.x(r.x))
            .top(self.y(r.y))
            .w(self.long(r.w))
            .h(self.long(r.h))
    }
}

/// How high a canvas `width` wide is to show `area`, with some room around it.
fn height_for(area: Rect, width: Pixels) -> Pixels {
    let around = size::S8 * 2.;
    let by = area.h as f32 / area.w.max(1) as f32;
    ((width - around) * by + around).clamp(size::LAYOUT_MIN_H, size::LAYOUT_MAX_H)
}

/// The part of `all` with the previews and a row of faces around them, for a
/// canvas this wide: as high as they need.
fn fitted(all: Rect, tiles: &[Rect], width: Pixels) -> Rect {
    let Some(around) = tiles.iter().copied().reduce(|a, b| a.with(&b)) else {
        return all;
    };
    let long = |n: i32, least: i32| n.max(least * AROUND) as f32;
    let (w, h) = (long(around.w, tiles[0].w), long(around.h, tiles[0].h));
    let edge = size::S8 * 2.;
    let margin = f32::from((size::LAYOUT_FACE + size::S4) * 2.);
    let (wide, most) = (
        f32::from(width - edge),
        f32::from(size::LAYOUT_MAX_H - edge),
    );
    // How much of the desktop a pixel is.
    let by = (w / (wide - margin).max(1.)).max(h / (most - margin));
    let least = f32::from(size::LAYOUT_MIN_H - edge);
    let high = (h / by + margin).clamp(least, most);
    let (w, h) = ((wide * by) as i32, (high * by) as i32);
    let middle = (around.x + around.w / 2, around.y + around.h / 2);
    within(all, middle, (w, h))
}

/// A box of `size` around `middle`, inside `all` where it fits.
fn within(all: Rect, middle: Spot, (w, h): (i32, i32)) -> Rect {
    let along = |middle: i32, long: i32, from: i32, room: i32| match long <= room {
        true => (middle - long / 2).clamp(from, from + room - long),
        // It shows more than there is: that's in the middle.
        false => from + (room - long) / 2,
    };
    let x = along(middle.0, w, all.x, all.w);
    let y = along(middle.1, h, all.y, all.h);
    Rect { x, y, w, h }
}

/// Where a tile's faces go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Faces {
    Under,
    Over,
    /// On it, at the bottom: there's no room elsewhere.
    On,
}

/// Under the tile where that covers no other and stays in sight, or else over
/// it, with room left for the faces under the tile above. `room` is how high
/// they are, on the desktop.
fn faces_go(tile: Rect, others: &[Rect], seen: Rect, room: i32) -> Faces {
    let is_free = |y: i32, h: i32| {
        let strip = Rect { y, h, ..tile };
        !others.iter().any(|o| o.overlaps(&strip))
    };
    if tile.bottom() + room <= seen.bottom() && is_free(tile.bottom(), room) {
        Faces::Under
    } else if tile.y - room >= seen.y && is_free(tile.y - room * 2, room * 2) {
        Faces::Over
    } else {
        Faces::On
    }
}

/// How big the faces under a tile `w` wide are: the same for a stack and for
/// one alone. EVE has three characters to an account, and as many fit.
fn face_long(w: Pixels) -> Pixels {
    let room = w - size::S2 * 2. - size::S8;
    (room / 3.).clamp(size::LAYOUT_FACE_MIN, size::LAYOUT_FACE)
}

/// How far it is from one face to the next in a row of `many`: closer, one over
/// the other, where the row would come near that of the tile beside it.
fn face_step(w: Pixels, side: Pixels, many: usize) -> Pixels {
    let gaps = many.saturating_sub(1).max(1) as f32;
    ((w - size::S8 - side) / gaps).clamp(size::S4, side + size::S2)
}

pub struct Canvas {
    layout: Entity<Layout>,
    shared: Shared,
    /// Where it was drawn.
    room: Rc<Cell<Bounds<Pixels>>>,
    /// The page's.
    scroll: ScrollHandle,
    /// The cycle order, which a link leads to.
    order: Landing,
    /// Which of what's said of the monitor fits in the toolbar.
    said: Rc<Cell<Option<usize>>>,
    focus: FocusHandle,
    press: Option<Press>,
    pan: Option<Pan>,
    band: Option<Band>,
    /// Space is down: the mouse moves the view.
    space: bool,
    /// A tile has the keyboard.
    on_tile: Cell<bool>,
    /// One of those whose turn is picked in one's own order, to move it.
    turn: Option<String>,
    /// X and Y of what's picked, on its monitor.
    fields: [Entity<InputState>; 2],
    /// What's typed in one of them, and isn't applied yet.
    typed: Option<(usize, i32)>,
    _subs: Vec<Subscription>,
}

impl Canvas {
    pub fn new(
        layout: &Entity<Layout>,
        shared: &Shared,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subs = vec![
            cx.observe(layout, |_, _, cx| cx.notify()),
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
        ];
        let fields = [0, 1].map(|i| {
            let input = cx.new(|cx| InputState::new(window, cx));
            subs.push(cx.subscribe_in(
                &input,
                window,
                move |this: &mut Self, input, ev: &InputEvent, window, cx| {
                    match ev {
                        // Not what's shown there meanwhile.
                        InputEvent::Change
                            if input.read(cx).focus_handle(cx).is_focused(window) =>
                        {
                            let n = input.read(cx).value().trim().parse::<i32>();
                            this.typed = n.ok().map(|n| (i, n));
                        }
                        InputEvent::Blur | InputEvent::PressEnter { .. } => this.apply_typed(cx),
                        _ => {}
                    }
                    cx.notify();
                },
            ));
            input
        });
        // The key can go up in another window.
        subs.push(cx.observe_window_activation(window, |this, _, cx| {
            this.space = false;
            cx.notify();
        }));
        Canvas {
            layout: layout.clone(),
            shared: shared.clone(),
            room: Rc::default(),
            scroll: scroll.clone(),
            order: Landing::new(cx),
            said: Rc::default(),
            focus: cx.focus_handle(),
            press: None,
            pan: None,
            band: None,
            space: false,
            on_tile: Cell::new(false),
            turn: None,
            fields,
            typed: None,
            _subs: subs,
        }
    }

    /// Something was pressed: the cycle order isn't marked any more.
    pub fn unmark(&mut self, cx: &mut Context<Self>) {
        if self.order.unmark() {
            cx.notify();
        }
    }

    fn change<R>(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Layout, &mut Context<Layout>) -> R,
    ) -> R {
        self.layout.update(cx, f)
    }

    /// The box around what's picked, and its corner on its monitor.
    fn picked(&self, cx: &App) -> Option<(Rect, Spot)> {
        let layout = self.layout.read(cx);
        let all = layout.picked_box(cx)?;
        let on = preview_layout::monitor_of(&layout.monitors, (all.x, all.y), (all.w, all.h));
        let from = on.map_or((0, 0), |m| (m.rect.x, m.rect.y));
        Some((all, (all.x - from.0, all.y - from.1)))
    }

    /// Move what's picked to what was typed. Before others are picked, as it
    /// isn't meant for them.
    fn apply_typed(&mut self, cx: &mut Context<Self>) {
        let Some((i, n)) = self.typed.take() else {
            return;
        };
        if let Some((_, at)) = self.picked(cx) {
            let by = n.saturating_sub([at.0, at.1][i]);
            if by != 0 {
                self.nudge(if i == 0 { (by, 0) } else { (0, by) }, cx);
            }
        }
    }

    fn nudge(&mut self, (x, y): Spot, cx: &mut Context<Self>) {
        if let Some((all, _)) = self.picked(cx) {
            let to = (all.x.saturating_add(x), all.y.saturating_add(y));
            self.change(cx, |l, cx| l.move_picked(to, cx));
        }
    }

    fn pick(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.change(cx, |l, cx| l.pick(name.into_iter().collect(), cx));
    }

    /// All there is to show: the monitors with previews.
    fn all(&self, places: &[Place], cx: &App) -> Option<Rect> {
        let monitors = self.layout.read(cx).drawn(places, cx);
        monitors.iter().map(|m| m.rect).reduce(|a, b| a.with(&b))
    }

    /// What's shown, and how high the canvas is for it.
    fn shown(&self, places: &[Place], cx: &App) -> Option<(Rect, Pixels)> {
        let layout = self.layout.read(cx);
        let width = self.room.get().size.width;
        let area = match (&layout.held, layout.lens) {
            (Some(held), _) => held.area,
            (None, Lens::Free(area)) => area,
            (None, Lens::Whole) => self.all(places, cx)?,
            (None, Lens::Fit) => {
                let size = layout.size(cx);
                let tiles: Vec<Rect> = places.iter().map(|p| Rect::new(p.at, size)).collect();
                fitted(self.all(places, cx)?, &tiles, width)
            }
        };
        (width > Pixels::ZERO).then(|| (area, height_for(area, width)))
    }

    fn scale(&self, places: &[Place], cx: &App) -> Option<Scale> {
        let (area, high) = self.shown(places, cx)?;
        Scale::new(area, gpui::size(self.room.get().size.width, high))
    }

    /// Zoom by `times`, with what's at `at` on the canvas staying there: its
    /// middle, if it isn't said.
    fn zoom(&mut self, times: f32, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let places = self.layout.read(cx).places(cx).0;
        let (Some(scale), Some(all), Some((_, high))) = (
            self.scale(&places, cx),
            self.all(&places, cx),
            self.shown(&places, cx),
        ) else {
            return;
        };
        if self.layout.read(cx).held.is_some() {
            return;
        }
        let room = gpui::size(self.room.get().size.width, high);
        let whole = Scale::new(all, room).map_or(scale.by, |s| s.by);
        // At the most, one preview fills most of it.
        let one = self.layout.read(cx).size(cx);
        let most = f32::from(room.width) / one.0.max(1) as f32 * CLOSEST;
        let by = (scale.by * times).min(most.max(whole));
        let lens = if by <= whole * 1.01 {
            Lens::Whole
        } else {
            let at = at.unwrap_or_else(|| {
                // What's picked, or else all: the one in view that's nearest to
                // their middle, as there may be nothing there.
                let picked = self.layout.read(cx).picked_places(cx);
                let these = if picked.is_empty() { &places } else { &picked };
                let tiles = || these.iter().map(|p| Rect::new(p.at, one));
                let around = tiles().reduce(|a, b| a.with(&b));
                let middle = around.map(|r| scale.put_at(r)).unwrap_or_default();
                let far = |p: &Point<Pixels>| {
                    let by = *p - middle;
                    f32::from(by.x).hypot(f32::from(by.y))
                };
                let is_seen = |p: &Point<Pixels>| {
                    let inside = |n: Pixels, long: Pixels| n >= Pixels::ZERO && n <= long;
                    inside(p.x, room.width) && inside(p.y, room.height)
                };
                let seen = tiles().map(|r| scale.put_at(r)).filter(is_seen);
                let nearest = seen.min_by(|a, b| far(a).total_cmp(&far(b)));
                nearest.unwrap_or(point(room.width / 2., room.height / 2.))
            });
            let there = scale.back(at);
            let long = |n: Pixels| f32::from(n) / by;
            let edge = size::S8;
            let (w, h) = (long(room.width - edge * 2.), long(room.height - edge * 2.));
            let from = (
                there.0 as f32 - long(at.x - edge),
                there.1 as f32 - long(at.y - edge),
            );
            let middle = ((from.0 + w / 2.) as i32, (from.1 + h / 2.) as i32);
            Lens::Free(within(all, middle, (w.round() as i32, h.round() as i32)))
        };
        self.change(cx, |l, cx| {
            l.lens = lens;
            cx.notify();
        });
    }

    fn wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        if !ev.modifiers.control {
            return;
        }
        // Not the page too.
        cx.stop_propagation();
        let turned = f32::from(ev.delta.pixel_delta(size::S24).y);
        let at = ev.position - self.room.get().origin;
        self.zoom((turned / WHEEL).exp(), Some(at), cx);
    }

    /// The mouse went down where no preview is.
    fn pressed_beside(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.apply_typed(cx);
        if self.space {
            return self.start_pan(ev, cx);
        }
        let others = match ev.modifiers.control {
            true => self.layout.read(cx).picked.clone(),
            false => Vec::new(),
        };
        self.change(cx, |l, cx| l.pick(others.clone(), cx));
        self.band = self.on_desktop(ev.position, cx).map(|at| Band {
            from: ev.position,
            is_drawn: false,
            ends: (at, at),
            others,
        });
    }

    fn banded(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let to = self.on_desktop(ev.position, cx);
        let (Some(band), Some(to)) = (&mut self.band, to) else {
            return;
        };
        band.is_drawn |= is_drag(band.from, ev.position);
        if band.is_drawn {
            band.ends.1 = to;
            let (all, others) = (Rect::between(band.ends.0, to), band.others.clone());
            self.change(cx, |l, cx| l.pick_in(all, &others, cx));
            cx.notify();
        }
    }

    /// Move the view with the mouse, unless all is in it.
    fn start_pan(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let layout = self.layout.read(cx);
        if layout.held.is_some() || self.band.is_some() || layout.lens == Lens::Whole {
            return;
        }
        let places = layout.places(cx).0;
        self.press = None;
        self.pan = self.scale(&places, cx).map(|s| Pan {
            from: ev.position,
            area: s.area,
            by: s.by,
        });
        cx.notify();
    }

    fn panned(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(pan) = &self.pan else { return };
        let by = |n: Pixels| (f32::from(n) / pan.by).round() as i32;
        let (go, a) = (ev.position - pan.from, pan.area);
        let middle = (a.x + a.w / 2 - by(go.x), a.y + a.h / 2 - by(go.y));
        let places = self.layout.read(cx).places(cx).0;
        let Some(all) = self.all(&places, cx) else {
            return;
        };
        let area = within(all, middle, (a.w, a.h));
        if area == a && self.layout.read(cx).lens == Lens::Fit {
            return;
        }
        self.change(cx, |l, cx| {
            l.lens = Lens::Free(area);
            cx.notify();
        });
    }

    // ---- the mouse and the keys -------------------------------------------

    fn pressed(
        &mut self,
        who: Vec<String>,
        at: Option<Spot>,
        is_face: bool,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The canvas has the keys while it's dragged: the tile may go.
        window.focus(&self.focus, cx);
        self.apply_typed(cx);
        cx.stop_propagation();
        if at.is_some() && self.space {
            return self.start_pan(ev, cx);
        }
        let mut press = Press {
            who,
            at,
            from: ev.position,
            is_face,
            click: Click::Nothing,
        };
        let first = press.who[0].clone();
        if at.is_some() && ev.modifiers.control {
            // The place, also by one of its faces.
            press.is_face = false;
            let is_picked = self.change(cx, |l, cx| l.toggle(&first, cx));
            self.press = is_picked.then_some(press);
            return;
        }
        if !is_face {
            let layout = self.layout.read(cx);
            let picked = layout.picked_places(cx);
            let to = self.on_desktop(ev.position, cx);
            // One that's picked, though another is over it.
            let under = to.and_then(|to| layout.picked_at(to, cx));
            let is_picked = under.is_some() || picked.iter().any(|p| p.has(&first));
            if picked.len() > 1 && is_picked {
                press.click = Click::Only(first.clone());
            } else if let Some(place) = under {
                press.click = Click::Next;
                (press.who, press.at) = (place.who, Some(place.at));
            }
        }
        if at.is_some() && matches!(press.click, Click::Nothing) {
            self.pick(Some(first), cx);
        }
        self.press = Some(press);
    }

    /// Where a point of the window is on the desktop.
    fn on_desktop(&self, at: Point<Pixels>, cx: &App) -> Option<Spot> {
        let places = self.layout.read(cx).places(cx).0;
        let scale = self.scale(&places, cx)?;
        Some(scale.back(at - self.room.get().origin))
    }

    fn moved(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.pan.is_some() {
            if ev.pressed_button.is_none() {
                self.pan = None;
                cx.notify();
            }
            return self.panned(ev, cx);
        }
        if self.band.is_some() {
            if ev.pressed_button != Some(MouseButton::Left) {
                return self.let_go(cx);
            }
            return self.banded(ev, cx);
        }
        let is_held = self.layout.read(cx).held.is_some();
        if self.press.is_none() && !is_held {
            return;
        }
        // Let go of outside the window.
        if ev.pressed_button != Some(MouseButton::Left) {
            return self.let_go(cx);
        }
        let places = self.layout.read(cx).places(cx).0;
        let Some(scale) = self.scale(&places, cx) else {
            return;
        };
        let on_desktop = |at: Point<Pixels>| scale.back(at - self.room.get().origin);
        let to = on_desktop(ev.position);
        if let Some(press) = &self.press {
            if !is_drag(press.from, ev.position) {
                return;
            }
            let Some(press) = self.press.take() else {
                return;
            };
            // A face becomes a tile, by its middle. A tile goes with all
            // that's picked, as it is itself.
            let (who, from) = match press.at.filter(|_| !press.is_face) {
                Some(_) => {
                    let picked = self.layout.read(cx).picked_places(cx).into_iter();
                    let picked = picked.map(|p| (p.who, Some(p.at)));
                    (picked.collect(), Some(on_desktop(press.from)))
                }
                None => (vec![(press.who, press.at)], None),
            };
            if !who.is_empty() {
                self.change(cx, |l, cx| l.hold(who, from, scale.area, cx));
            }
        }
        let snaps = self.layout.read(cx).snap && !ev.modifiers.alt;
        let near = snaps.then_some((SNAP / scale.by).round() as i32);
        self.change(cx, |l, cx| l.drag(to, near, cx));
    }

    fn stop_pan(&mut self, cx: &mut Context<Self>) {
        if self.pan.take().is_some() {
            cx.notify();
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        // A face without a place that's clicked gets one.
        if let Some(press) = self.press.take() {
            if press.at.is_none() {
                self.change(cx, |l, cx| l.place_free(&press.who[0], cx));
            } else {
                match press.click {
                    Click::Nothing => {}
                    Click::Only(name) => self.pick(Some(name), cx),
                    Click::Next => {
                        if let Some(at) = self.on_desktop(press.from, cx) {
                            self.change(cx, |l, cx| l.pick_next(at, cx));
                        }
                    }
                }
            }
        }
        if self.pan.take().is_some() | self.band.take().is_some() {
            cx.notify();
        }
        self.change(cx, |l, cx| l.drop(cx));
    }

    /// Space goes down or up. Over the canvas it's to move the view, and not
    /// for the button that was clicked last; a tile is picked by it.
    fn space(&mut self, ev: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let is_over = self.room.get().contains(&window.mouse_position());
        let is_space = ev.keystroke.key == "space" && !ev.keystroke.modifiers.modified();
        if is_space && is_over && !self.on_tile.get() {
            cx.stop_propagation();
            if !self.space {
                self.space = true;
                cx.notify();
            }
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let (key, with) = (ev.keystroke.key.as_str(), &ev.keystroke.modifiers);
        if with.control && key == "z" {
            cx.stop_propagation();
            return self.change(cx, |l, cx| l.undo(cx));
        }
        if with.control && key == "a" && self.layout.read(cx).held.is_none() {
            cx.stop_propagation();
            return self.change(cx, |l, cx| l.pick_all(cx));
        }
        if with.control || with.alt || with.platform {
            return;
        }
        let step = if with.shift { 10 } else { 1 };
        let by = match key {
            "left" => (-step, 0),
            "right" => (step, 0),
            "up" => (0, -step),
            "down" => (0, step),
            "escape" => {
                let layout = self.layout.read(cx);
                let (is_held, is_picked) = (layout.held.is_some(), !layout.picked.is_empty());
                self.press = None;
                if let Some(band) = self.band.take() {
                    self.change(cx, |l, cx| l.pick(band.others, cx));
                    cx.notify();
                } else if is_held {
                    self.change(cx, |l, cx| l.cancel(cx));
                } else if is_picked {
                    self.pick(None, cx);
                } else {
                    return;
                }
                return cx.stop_propagation();
            }
            _ => return,
        };
        // A link led to the order: the layout may be out of view.
        if self.order.start.is_focused(window) {
            return;
        }
        if self.layout.read(cx).held.is_none() && !self.layout.read(cx).picked.is_empty() {
            cx.stop_propagation();
            self.nudge(by, cx);
        }
    }

    // ---- drawing ----------------------------------------------------------

    /// A character's portrait, ringed while its client runs.
    fn face(&self, name: &str, side: Pixels, window: &Window, cx: &App) -> Div {
        let t = tokens(window, cx);
        let layout = self.layout.read(cx);
        let runs = layout.running.iter().any(|n| n == name);
        let pilots = self.shared.pilots.read(cx);
        let there = (layout.owner(name, cx)).and_then(|o| face_of(o, face_side(window), pilots));
        let inner = side - size::LINE * 2.;
        div()
            .flex_none()
            .size(side)
            .border(size::LINE)
            .border_color(color(if runs { t.positive } else { t.border_field }))
            .bg(color(t.surface_sunken))
            .overflow_hidden()
            .child(picture(
                there,
                inner,
                icons::portrait(),
                color(t.text_secondary),
            ))
    }

    /// One of a stack, to drag out of it.
    fn stack_face(
        &self,
        name: &str,
        side: Pixels,
        place: &Place,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let layout = self.layout.read(cx);
        let runs = layout.running.iter().any(|n| n == name);
        let is_held = layout.held.is_some();
        let (who, at) = (vec![name.to_string()], place.at);
        // One alone is moved by its face as by its tile.
        let is_stack = place.who.len() > 1;
        self.face(name, side, window, cx)
            .id(ElementId::Name(format!("face-{name}").into()))
            .cursor(CursorStyle::OpenHand)
            .hover(|s| s.border_color(color(t.border_primary)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev, window, cx| {
                    this.pressed(who.clone(), Some(at), is_stack, ev, window, cx)
                }),
            )
            .when(!is_held, |d| {
                let runs = if runs { ", running" } else { "" };
                d.tip(match is_stack {
                    true => format!("{name}{runs}. Drag it out for a place of its own"),
                    false => format!("{name}{runs}"),
                })
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        place: &Place,
        number: Option<usize>,
        places: &[Place],
        monitors: &[Monitor],
        scale: Scale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let layout = self.layout.read(cx);
        let size = layout.size(cx);
        let rect = Rect::new(place.at, size);
        let face = layout.face(place, cx).clone();
        let runs = layout.running.contains(&face);
        let mark = layout.mark(&face, cx);
        let held = layout.held.as_ref();
        let is_held = held.is_some_and(|h| h.has(place));
        let onto = held.is_some_and(|h| h.onto == Some(place.at)) && is_held;
        let is_picked = layout.is_picked(place) || is_held;
        let live = layout.pictures.get(&face).cloned();
        let is_stack = place.who.len() > 1;

        // What's behind the first of a stack: the edges of the others.
        let behind = (1..place.who.len().min(3)).rev().map(|n| {
            let by = size::LAYOUT_BEHIND * n as f32;
            div()
                .absolute()
                .left(by)
                .top(-by)
                .size_full()
                .bg(color(t.surface_raised))
                .border(size::LINE)
                .border_color(color(t.border_control))
        });
        let behind: Vec<_> = behind.collect();

        let (w, h) = (scale.long(size.0), scale.long(size.1));
        let big = (h - size::LIST_ROW - size::S4)
            .min(w)
            .min(size::PLACE_PICTURE);
        let side = face_long(w);
        let go = {
            let others = places.iter().filter(|p| *p != place);
            let others: Vec<Rect> = others.map(|p| Rect::new(p.at, size)).collect();
            let on = preview_layout::monitor_of(monitors, place.at, size);
            let on = on.map_or(scale.area, |m| m.rect);
            let room = side + size::S2 * 2.;
            let high = (f32::from(room) / scale.by).ceil() as i32;
            faces_go(rect, &others, on, high)
        };
        // Where they have no room but on it, a stack's faces are there instead
        // of the portrait, and one alone has its portrait.
        let has_portrait =
            live.is_none() && big >= size::LAYOUT_FACE && (go != Faces::On || !is_stack);
        let has_faces = go != Faces::On || is_stack || !has_portrait;
        let portrait = has_portrait.then(|| {
            div()
                .absolute()
                .top_0()
                .bottom(size::LIST_ROW)
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.face(&face, big, window, cx))
        });
        // The number is before the name where it can't be over it.
        let is_low = h < size::LIST_ROW * 2.;
        let label = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(size::LIST_ROW)
            .flex()
            .items_center()
            .px(size::S4)
            .when(is_low && number.is_some(), |d| {
                d.pl(size::LIST_ROW + size::S4)
            })
            .text_size(text::DETAIL)
            // As the active client's preview in the game.
            .map(|d| match is_picked {
                true => d.bg(color(t.primary)).text_color(color(t.map_background)),
                false => d
                    .bg(color(t.surface_tooltip).opacity(LABEL))
                    .text_color(color(if runs { t.text_strong } else { t.text }))
                    .group_hover(TILE, |s| {
                        s.bg(color(t.primary_hover))
                            .text_color(color(t.text_strong))
                    }),
            })
            .gap(size::S4)
            .child(div().flex_1().min_w_0().truncate().child(face.clone()))
            .children(mark.map(chevrons));
        let badge = number.map(|n| {
            div()
                .absolute()
                .map(|d| if is_low { d.bottom_0() } else { d.top_0() })
                .left_0()
                .flex()
                .items_center()
                .justify_center()
                .min_w(size::LIST_ROW)
                .h(size::LIST_ROW)
                .px(size::S4)
                .bg(color(t.primary_fill))
                .text_size(text::DETAIL)
                .text_color(color(t.text_strong))
                .child(n.to_string())
        });

        let id = ElementId::Name(format!("tile-{}", place.who[0]).into());
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let ring = frame::shows_ring(&focus, window);
        if focus.is_focused(window) {
            self.on_tile.set(true);
        }
        let says = match number {
            Some(n) => format!("{n}, {}", place.who.join(", ")),
            None => place.who.join(", "),
        };
        let says = match mark {
            Some(mark) => format!("{says}; {face}: {}", mark.role.words()),
            None => says,
        };
        let (who, at, by_key) = (place.who.clone(), place.at, place.who[0].clone());
        let body = div()
            .id(id)
            .group(TILE)
            .role(Role::Button)
            .aria_label(SharedString::from(says))
            .aria_selected(is_picked)
            .track_focus(&focus.tab_index(0).tab_stop(true))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(color(t.surface_sunken))
            .border(size::LINE)
            .border_color(color(match (is_picked, runs) {
                (true, _) => t.border_primary,
                (_, true) => t.positive,
                _ => t.border_control,
            }))
            .cursor(match is_held || self.pan.is_some() {
                true => CursorStyle::ClosedHand,
                false => CursorStyle::OpenHand,
            })
            .children(live.map(|l| img(l).absolute().size_full().object_fit(ObjectFit::Fill)))
            .children(portrait)
            .child(label)
            .children(badge)
            .when(onto || ring, |d| {
                d.child(frame::inner_focus_ring(color(t.border_primary)))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev, window, cx| {
                    this.pressed(who.clone(), Some(at), false, ev, window, cx)
                }),
            )
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                let arrow = matches!(ev.keystroke.key.as_str(), "left" | "right" | "up" | "down");
                let mut plain = ev.clone();
                plain.keystroke.modifiers.control = false;
                if frame::is_press(ev) {
                    cx.stop_propagation();
                    this.pick(Some(by_key.clone()), cx);
                } else if frame::is_press(&plain) {
                    // With Ctrl: it too, or no more.
                    cx.stop_propagation();
                    this.change(cx, |l, cx| l.toggle(&by_key, cx));
                } else if arrow && !is_picked {
                    // The arrows move it: the canvas has them next.
                    this.pick(Some(by_key.clone()), cx);
                }
            }));

        let faces = has_faces.then(|| {
            let step = face_step(w, side, place.who.len());
            let mut each: Vec<_> = place.who.iter().enumerate().collect();
            // Where they're over each other, the one running is whole.
            let running = &self.layout.read(cx).running;
            each.sort_by_key(|(_, n)| running.contains(n));
            let faces: Vec<_> = (each.into_iter())
                .map(|(i, name)| {
                    let face = self.stack_face(name, side, place, window, cx);
                    let at = div().absolute().top(size::S2).left(step * i as f32);
                    at.child(face)
                })
                .collect();
            let strip = div()
                .absolute()
                .w(step * (place.who.len() - 1) as f32 + side)
                .h(side + size::S2 * 2.)
                .children(faces);
            match go {
                Faces::Under => strip.left_0().top(h),
                // Clear of the edges behind it.
                Faces::Over => strip.left_0().bottom(h + size::LAYOUT_BEHIND * 2.),
                // Clear of its number.
                Faces::On => strip.right_0().bottom(size::LIST_ROW),
            }
        });
        scale.put(rect).children(behind).child(body).children(faces)
    }

    /// The lines what's held snapped to, and where it is.
    fn guides(&self, monitors: &[Monitor], scale: Scale, window: &Window, cx: &App) -> Vec<Div> {
        let layout = self.layout.read(cx);
        let Some(held) = &layout.held else {
            return Vec::new();
        };
        let t = tokens(window, cx);
        let line = || div().absolute().bg(color(t.primary));
        let down = held
            .guides
            .x
            .map(|x| line().left(scale.x(x)).top_0().bottom_0().w(size::LINE));
        let across = held
            .guides
            .y
            .map(|y| line().top(scale.y(y)).left_0().right_0().h(size::LINE));
        // The middle of the monitor, both ways, under them.
        let middle = held.on.into_iter().flat_map(|on| {
            let line = || div().absolute().bg(color(t.border_control));
            let (x, y) = (on.x + on.w / 2, on.y + on.h / 2);
            [
                line()
                    .left(scale.x(x))
                    .top(scale.y(on.y))
                    .w(size::LINE)
                    .h(scale.long(on.h)),
                line()
                    .left(scale.x(on.x))
                    .top(scale.y(y))
                    .w(scale.long(on.w))
                    .h(size::LINE),
            ]
        });
        let (at, long) = (held.at, held.group.size);
        let on = preview_layout::monitor_of(monitors, at, long);
        let from = on.map_or((0, 0), |m| (m.rect.x, m.rect.y));
        let says = match held.onto {
            Some(_) => {
                let places = layout.places(cx).0;
                let mut mates = (places.iter().filter(|p| held.has(p)))
                    .flat_map(|p| &p.who)
                    .filter(|n| !held.group.has(n));
                let mate = mates.next().cloned().unwrap_or_default();
                format!("Stack with {mate}")
            }
            None => format!("{}, {}", at.0 - from.0, at.1 - from.1),
        };
        let top = scale.y(at.1);
        let bottom = top + scale.long(long.1) + size::LAYOUT_FACE + size::S8;
        let low = bottom + size::CHECK_ROW > scale.y(scale.area.bottom());
        let tip = div()
            .absolute()
            .left(scale.x(at.0))
            // Under it, clear of its faces, or over it at the bottom.
            .top(if low {
                top - size::S8 - size::FORM_ROW
            } else {
                bottom
            })
            .px(size::S8)
            .py(size::S2)
            .bg(color(t.surface_tooltip))
            .border(size::LINE)
            .border_color(color(t.border_field))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .whitespace_nowrap()
            .child(says);
        (middle.chain(down).chain(across).chain([tip])).collect()
    }

    fn canvas(
        &self,
        places: &[Place],
        numbers: &[Option<usize>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let (view, room) = (cx.entity_id(), self.room.clone());
        let (scroll, layout) = (self.scroll.clone(), self.layout.clone());
        let measure = gpui::canvas(
            move |bounds, _, cx| {
                let in_view = bounds.intersects(&scroll.bounds());
                cx.defer(move |cx| layout.update(cx, |l, cx| l.in_view(in_view, cx)));
                // Scrolling moves it, which changes nothing in it.
                if room.replace(bounds).size != bounds.size {
                    cx.defer(move |cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        );
        let high = self.shown(places, cx).map_or(size::LAYOUT_MIN_H, |s| s.1);
        let monitors = self.layout.read(cx).monitors.clone();
        let mut inside: Vec<gpui::AnyElement> = Vec::new();
        match self.scale(places, cx) {
            Some(scale) => {
                let layout = self.layout.read(cx);
                let drawn = layout.drawn(places, cx);
                inside.extend(drawn.iter().map(|m| {
                    // One alone is named over the canvas.
                    let name = (drawn.len() > 1).then(|| {
                        div()
                            .absolute()
                            .bottom(size::S4)
                            .right(size::S8)
                            .text_size(text::DETAIL)
                            .text_color(color(t.text_secondary))
                            .child(says_monitor(m))
                    });
                    scale
                        .put(m.rect)
                        .bg(color(t.map_background))
                        .border(size::LINE)
                        .border_color(color(t.border_field))
                        .children(name)
                        .into_any_element()
                }));
                let wide = f32::from(scale.long(layout.size(cx).0)) * window.scale_factor();
                self.layout
                    .update(cx, |l, _| l.want_pictures(wide.ceil() as u32));
                // The one held over all, and those running over those that
                // don't: they're what's seen in the game.
                let layout = self.layout.read(cx);
                let is_up = |p: &Place| {
                    let held = layout.held.as_ref();
                    let is_held = held.is_some_and(|h| h.has(p));
                    let runs = p.who.iter().any(|n| layout.running.contains(n));
                    let is_picked = layout.is_picked(p);
                    (is_held, runs, is_picked)
                };
                let mut tiles: Vec<_> = places.iter().zip(numbers).collect();
                tiles.sort_by_key(|(p, _)| is_up(p));
                for (place, number) in tiles {
                    let tile = self.tile(place, *number, places, &monitors, scale, window, cx);
                    inside.push(tile.into_any_element());
                }
                // Where those picked are, also under another.
                let picked = self.layout.read(cx).picked_places(cx);
                inside.extend(picked.into_iter().map(|p| {
                    let size = self.layout.read(cx).size(cx);
                    let line = div().size_full().border(size::S2);
                    let line = line.border_color(color(t.border_primary));
                    scale.put(Rect::new(p.at, size)).child(line).into_any_element()
                }));
                let guides = self.guides(&monitors, scale, window, cx);
                inside.extend(guides.into_iter().map(IntoElement::into_any_element));
                let band = self.band.as_ref().filter(|b| b.is_drawn);
                inside.extend(band.map(|b| {
                    scale
                        .put(Rect::between(b.ends.0, b.ends.1))
                        .bg(color(t.primary).opacity(BAND))
                        .border(size::LINE)
                        .border_color(color(t.primary))
                        .into_any_element()
                }));
            }
            None if monitors.is_empty() => inside.push(
                div()
                    .p(size::S16)
                    .child(Note::new(
                        "The monitors are known once Dopamisk runs: start it to lay out the previews.",
                        Tone::Secondary,
                    ))
                    .into_any_element(),
            ),
            None => {}
        }
        div()
            .id("canvas")
            .relative()
            .w_full()
            .h(high)
            .overflow_hidden()
            .bg(color(t.surface_sunken))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev, window, cx| this.pressed_beside(ev, window, cx)),
            )
            .on_scroll(cx.listener(|this, ev, _, cx| this.wheel(ev, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, ev, window, cx| {
                    window.focus(&this.focus, cx);
                    this.apply_typed(cx);
                    this.start_pan(ev, cx)
                }),
            )
            .map(|d| match (&self.pan, self.space) {
                (Some(_), _) => d.cursor(CursorStyle::ClosedHand),
                (None, true) => d.cursor(CursorStyle::OpenHand),
                (None, false) => d,
            })
            .child(measure.absolute().size_full())
            .children(inside)
    }

    fn toolbar(
        &self,
        places: &[Place],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let layout = self.layout.read(cx);
        let drawn = layout.drawn(places, cx);
        // Several are named on the canvas.
        let says = drawn.first().filter(|_| drawn.len() == 1);
        let says = says.map(|m| [says_monitor(m), says_size(m)].map(SharedString::from));
        let fits = says.clone().zip(self.said.get()).map(|(s, i)| s[i].clone());
        // The first that fits in the room that's left, if any does.
        let (view, said) = (cx.entity_id(), self.said.clone());
        let measure = gpui::canvas(
            move |bounds, window, cx| {
                let style = window.text_style();
                let fits = says.and_then(|says| {
                    says.into_iter().position(|s| {
                        let run = style.to_run(s.len());
                        let line = window.text_system().shape_line(s, text::BODY, &[run], None);
                        line.width.ceil() <= bounds.size.width
                    })
                });
                if said.replace(fits) != fits {
                    cx.defer(move |cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        );
        let monitor = div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .justify_end()
            .text_size(text::BODY)
            .text_color(color(t.text_secondary))
            .whitespace_nowrap()
            .child(measure.absolute().inset_0())
            .children(fits);
        let view = cx.entity();
        let step = |id: &'static str, icon, label: &'static str, times: f32| {
            let view = view.clone();
            Button::icon_only(id, icon, label)
                .tip(format!("{label} (Ctrl+scroll)"))
                .on_click(move |_, _, cx| view.update(cx, |v, cx| v.zoom(times, None, cx)))
        };
        let closer = step("zoom-in", icons::ZOOM_IN, "Zoom In", STEP);
        let away = step("zoom-out", icons::ZOOM_OUT, "Zoom Out", 1. / STEP)
            .disabled(layout.lens == Lens::Whole);
        let (zoom, snap, undo) = (
            self.layout.clone(),
            self.layout.clone(),
            self.layout.clone(),
        );
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(size::S16)
            .min_h(size::FORM_ROW)
            .child(
                Radios::new("layout-zoom", ["Whole Monitor", "Fit to Previews"])
                    .selected(match layout.lens {
                        Lens::Whole => Some(0),
                        Lens::Fit => Some(1),
                        Lens::Free(_) => None,
                    })
                    .on_select(move |i, _, cx| {
                        zoom.update(cx, |l, cx| {
                            l.lens = if i == 1 { Lens::Fit } else { Lens::Whole };
                            cx.notify();
                        })
                    }),
            )
            .child(row().gap(size::S4).child(away).child(closer))
            .child(
                row()
                    .child(
                        Checkbox::new("layout-snap")
                            .label("Snap")
                            .checked(layout.snap)
                            .on_change(move |on, _, cx| {
                                snap.update(cx, |l, cx| {
                                    l.snap = on;
                                    cx.notify();
                                })
                            }),
                    )
                    .child(HelpIcon::new(
                        "layout-snap-help",
                        "Previews line up with each other, and with the edges and the middle of \
                         the monitor. Several do as one box. Hold Alt to place them freely.",
                    )),
            )
            .child(monitor)
            .child(
                Button::new("layout-undo", "Undo")
                    .disabled(!layout.can_undo())
                    .on_click(move |_, _, cx| undo.update(cx, |l, cx| l.undo(cx))),
            )
    }

    /// What's picked: who, where, and its stack.
    fn strip(
        &self,
        places: &[Place],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        // Always as high: what's under it would move else.
        let strip = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(size::S16)
            .gap_y(size::S4)
            .min_h(size::LAYOUT_STRIP)
            .px(size::S12)
            .py(size::S8)
            .bg(color(t.surface_raised))
            .border(size::LINE)
            .border_color(color(t.divider));
        let picked = self.layout.read(cx).picked_places(cx);
        let Some((_, at)) = self.picked(cx) else {
            let say = "Drag a preview to move it. Drop it on another of its account to stack \
                       them, or drag a face out of a stack. To move several, drag a box around \
                       them or Ctrl+click them.";
            return strip.child(Note::new(say, Tone::Secondary).dense());
        };
        let layout = self.layout.read(cx);
        let one = picked.first().filter(|_| picked.len() == 1);
        let (title, detail) = match one {
            Some(place) => {
                let running = place.who.iter().find(|n| layout.running.contains(n));
                let account = layout.account_of(place);
                let detail = match (place.who.len(), account, running) {
                    (1, Some(account), Some(_)) => format!("{account}, running"),
                    (1, None, Some(_)) => "Running".into(),
                    (_, account, running) => {
                        let runs = running.map(|n| format!("{n} is running"));
                        let all: Vec<String> = account.into_iter().chain(runs).collect();
                        all.join(", ")
                    }
                };
                (place.who.join(", "), detail)
            }
            None => {
                let who: Vec<_> = picked.iter().map(|p| layout.face(p, cx).as_str()).collect();
                (format!("{} previews", picked.len()), who.join(", "))
            }
        };
        let words = div()
            .flex_1()
            .min_w(size::FIELD_MIN)
            .child(
                div()
                    .text_size(text::BODY)
                    .text_color(color(t.text_strong))
                    .child(Truncated::new("picked", title)),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(text::DETAIL)
                        .text_color(color(t.text_secondary))
                        .child(Truncated::new("picked-detail", detail)),
                )
            });
        let can_stack = one.is_some_and(|p| layout.has_alts_elsewhere(p, places));
        let (split, stack) = (self.layout.clone(), self.layout.clone());
        let buttons = row()
            .when(one.is_some_and(|p| p.who.len() > 1), |d| {
                d.child(
                    Button::new("split", "Split Stack")
                        .tip("A place of its own for each of them")
                        .on_click(move |_, _, cx| split.update(cx, |l, cx| l.split(cx))),
                )
            })
            .when(can_stack, |d| {
                d.child(
                    Button::new("stack", "Stack Alts")
                        .tip("All characters of this account at this place")
                        .on_click(move |_, _, cx| stack.update(cx, |l, cx| l.stack(cx))),
                )
            });
        let numbers = [("X", at.0), ("Y", at.1)].into_iter().enumerate();
        let numbers: Vec<_> = numbers
            .map(|(i, (label, n))| {
                let input = &self.fields[i];
                // Not while it's typed in.
                if !input.read(cx).focus_handle(cx).is_focused(window) {
                    let (input, n) = (input.clone(), n.to_string());
                    window.defer(cx, move |window, cx| set_text(&input, &n, window, cx));
                }
                let view = cx.entity();
                let number = TextInput::new(input).accessibility_label(label).number(
                    move |action, window, cx| {
                        view.update(cx, |this, cx| {
                            let by = match action {
                                StepAction::Increment => 1,
                                StepAction::Decrement => -1,
                            };
                            this.nudge(if i == 0 { (by, 0) } else { (0, by) }, cx);
                            if let Some((_, at)) = this.picked(cx) {
                                let n = [at.0, at.1][i].to_string();
                                set_text(&this.fields[i], &n, window, cx);
                            }
                        });
                    },
                );
                div()
                    .flex()
                    .items_center()
                    .gap(size::S4)
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child(label)
                    .child(div().w(size::NUMBER_FIELD).child(number))
            })
            .collect();
        strip
            .child(words)
            .child(div().flex().gap(size::S8).children(numbers))
            .child(buttons)
    }

    /// Those who have no place yet, to drag onto the canvas or to click.
    fn unplaced(
        &self,
        without: &[String],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if without.is_empty() {
            return None;
        }
        let t = tokens(window, cx);
        let faces: Vec<_> = (without.iter())
            .map(|name| {
                let (who, by_key) = (vec![name.clone()], name.clone());
                self.face(name, size::PLACE_PICTURE_SMALL, window, cx)
                    .id(ElementId::Name(format!("unplaced-{name}").into()))
                    .role(Role::Button)
                    .aria_label(SharedString::from(format!("Place {name}")))
                    .tab_index(0)
                    .cursor(CursorStyle::OpenHand)
                    .hover(|s| s.border_color(color(t.border_primary)))
                    .focus_visible(|s| s.border_color(color(t.border_primary)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev, window, cx| {
                            this.pressed(who.clone(), None, true, ev, window, cx)
                        }),
                    )
                    .on_key_down(cx.listener(move |this, ev, _, cx| {
                        if frame::is_press(ev) {
                            cx.stop_propagation();
                            this.change(cx, |l, cx| l.place_free(&by_key, cx));
                        }
                    }))
                    .tip(name.clone())
            })
            .collect();
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(size::S4)
            .min_h(size::FORM_ROW)
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(div().pr(size::S8).child("Not placed yet"))
            .children(faces)
            .child(HelpIcon::new(
                "unplaced-help",
                "Drag one onto the monitor, or click it for the next free spot. One that isn't \
                 placed goes there when its client starts.",
            ));
        Some(row)
    }

    /// The cycle order, one for each place: those of a stack are together.
    fn order_section(
        &self,
        places: &[Place],
        numbers: &[Option<usize>],
        without: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Section {
        let layout = self.layout.read(cx);
        let follows = layout.follows();
        let order = layout.order(cx);
        let mut each: Vec<(usize, Vec<String>)> = (places.iter().zip(numbers))
            .filter_map(|(p, n)| Some((n.as_ref()?, p)))
            .map(|(_, p)| {
                let who = p.who.iter().filter(|n| order.contains(n)).cloned();
                (0, who.collect())
            })
            .chain((without.iter().filter(|n| order.contains(n))).map(|n| (0, vec![n.clone()])))
            .collect();
        for (at, who) in &mut each {
            *at = order.iter().position(|n| who.contains(n)).unwrap_or(0);
        }
        each.sort();
        let each: Vec<Vec<String>> = each.into_iter().map(|(_, who)| who).collect();
        // Who each shows is who its tile does, though it's not in the order.
        let faces: Vec<String> = (each.iter())
            .map(|who| {
                let place = places.iter().find(|p| p.has(&who[0]));
                place.map_or(&who[0], |p| layout.face(p, cx)).clone()
            })
            .collect();
        let turn = self.turn.as_ref().filter(|_| !follows);
        let at = each
            .iter()
            .position(|who| turn.is_some_and(|p| who.contains(p)));

        let set = self.layout.clone();
        let mut section = Section::new("Cycle Order")
            .subtitle("The order Forward and Backward go through the clients in.")
            .help(
                "Following the layout, it goes row by row, each from left to right, and changes \
                 as you move the previews. A stack counts once. Characters are added to it, and \
                 taken out, in Characters.",
            )
            .child(
                Radios::new("cycle-order", ["Follows the Layout", "Custom Order"])
                    .selected(Some(usize::from(!follows)))
                    .on_select(move |i, _, cx| set.update(cx, |l, cx| l.set_follows(i == 0, cx))),
            );
        if each.is_empty() {
            return section.child(Note::new(
                "Nobody is in it yet: add some on the Characters tab.",
                Tone::Secondary,
            ));
        }
        let move_to = |from: usize, to: usize| {
            let (layout, each) = (self.layout.clone(), each.clone());
            move |cx: &mut App| {
                // Before the one there, or after it on the way to the end.
                let next = if to > from { to + 1 } else { to };
                let next = each.get(next).cloned();
                layout.update(cx, |l, cx| l.reorder(each[from].clone(), next, cx));
            }
        };
        let says = match follows {
            true => {
                "Forward goes from left to right, as the previews are laid out above. Move \
                     a preview to change it."
            }
            false => {
                "Forward goes from left to right. Drag one to move it, or pick one and use \
                      the arrows."
            }
        };
        let turns: Vec<_> = (each.iter().zip(&faces).enumerate())
            .map(|(i, (who, face))| {
                let turn = self.turn(who, i, face, window, cx);
                match follows {
                    // To look at: it's the layout's.
                    true => {
                        let id = ElementId::Name(format!("turn-{}", who[0]).into());
                        turn.id(id).tip(who.join(", ")).into_any_element()
                    }
                    false => self
                        .movable(turn, i, at == Some(i), &each, window, cx)
                        .into_any_element(),
                }
            })
            .collect();
        section = section.child(Note::new(says, Tone::Secondary)).child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(size::S4)
                .py(size::S4)
                .children(turns),
        );
        if !follows {
            let step = |id: &'static str, icon, label: &'static str, to: Option<usize>| {
                let go = at.zip(to).map(|(from, to)| move_to(from, to));
                Button::icon_only(id, icon, label)
                    .disabled(go.is_none())
                    .on_click(move |_, _, cx| {
                        if let Some(go) = &go {
                            go(cx)
                        }
                    })
            };
            let earlier = at.and_then(|at| at.checked_sub(1));
            let later = at.map(|at| at + 1).filter(|to| *to < each.len());
            section = section.child(
                row()
                    .child(step("earlier", icons::MOVE_LEFT, "Move Earlier", earlier))
                    .child(step("later", icons::MOVE_RIGHT, "Move Later", later)),
            );
        }
        section
    }

    /// One place in the cycle order: its number, who it shows, and the others
    /// of its stack, small, under them.
    fn turn(&self, who: &[String], i: usize, face: &str, window: &Window, cx: &App) -> Div {
        let t = tokens(window, cx);
        let others = who.iter().filter(|n| *n != face);
        let others: Vec<_> = others
            .map(|n| self.face(n, size::MENU_PORTRAIT, window, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(size::S2)
            .p(size::S2)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child(format!("{}", i + 1))
            .child(self.face(face, size::PLACE_PICTURE, window, cx))
            .child(div().flex().gap(size::S2).children(others))
    }

    /// The same, to move it in one's own order.
    fn movable(
        &self,
        turn: Div,
        i: usize,
        is_picked: bool,
        each: &[Vec<String>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let who = &each[i];
        let id = ElementId::Name(format!("order-{}", who[0]).into());
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = frame::KeyPress::new(&id, &focus, window, cx);
        let names: SharedString = who.join(", ").into();
        let (to_pick, ghost) = (who[0].clone(), names.clone());
        let (state, all) = (self.layout.clone(), each.to_vec());
        gpui_base::Button::new(id)
            .track_focus(&focus)
            .accessibility_label(format!("{}, {names}", i + 1))
            .aria_selected(is_picked)
            .relative()
            .flex_none()
            .border(size::LINE)
            .cursor(CursorStyle::OpenHand)
            .map(|b| match is_picked {
                true => b
                    .border_color(color(t.border_primary))
                    .bg(color(t.selected)),
                false => b
                    .border_color(gpui::transparent_black())
                    .hover(|s| s.bg(color(t.hover))),
            })
            .map(|b| keys.listen(b))
            .when(frame::shows_ring(&focus, window), |b| {
                b.child(frame::focus_ring(Cut::None, color(t.border_primary)))
            })
            .child(turn)
            .map(|b| {
                b.on_drag(InOrder(i), move |_, _, _, cx| {
                    let name = ghost.clone();
                    cx.new(|_| DragGhost(name))
                })
                .drag_over::<InOrder>(move |s, _, _, _| s.border_color(color(t.border_primary)))
                .on_drop(move |from: &InOrder, _, cx| {
                    let from = from.0;
                    if from != i && from < all.len() {
                        let next = all.get(if i > from { i + 1 } else { i }).cloned();
                        state.update(cx, |l, cx| l.reorder(all[from].clone(), next, cx));
                    }
                })
            })
            .tip(names)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.turn = Some(to_pick.clone());
                cx.notify();
            }))
    }
}

/// "DP-1, 3840 × 2160".
fn says_monitor(m: &Monitor) -> String {
    match m.name.is_empty() {
        true => says_size(m),
        false => format!("{}, {}", m.name, says_size(m)),
    }
}

fn says_size(m: &Monitor) -> String {
    format!("{} × {}", m.rect.w, m.rect.h)
}

/// Whether the pointer went far enough to drag.
fn is_drag(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let by = to - from;
    f32::from(by.x).hypot(f32::from(by.y)) >= SLACK
}

/// How much the box that picks previews hides of them.
const BAND: f32 = 0.15;
/// A tile's hover, for its name.
const TILE: &str = "layout-tile";
/// How much a tile's name hides of the picture under it.
const LABEL: f32 = 0.8;

impl Render for Canvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.on_tile.set(false);
        let files = self.layout.read(cx).files.clone();
        want_faces(&files, face_side(window), &self.shared, cx);
        let layout = self.layout.read(cx);
        let (places, without) = layout.places(cx);
        let numbers = preview_layout::numbers(&layout.order(cx), &places);
        let has_previews = self.shared.config(cx).display_mode == DisplayMode::Previews;
        let order = self.order_section(&places, &numbers, &without, window, cx);
        if !has_previews {
            self.layout.update(cx, |l, cx| l.in_view(false, cx));
        }
        // The canvas over it has its height once its width is known.
        let is_laid_out = !has_previews || self.room.get().size.width > Pixels::ZERO;
        if is_laid_out && self.layout.update(cx, |l, _| std::mem::take(&mut l.led)) {
            self.order.go_to(&self.scroll, window);
        }
        let order = self.order.around(order, window, cx);
        let drawn = has_previews.then(|| {
            Section::new("Preview Layout")
                .subtitle("Where each preview is, on your monitor.")
                .help(
                    "Changes apply at once. A preview dragged in the game moves here too. \
                     Ctrl+click or a box around them picks several, Ctrl+A picks all, and they \
                     move together. The arrow keys move what's picked by a pixel, or by 10 with \
                     Shift. Click again to pick one that's covered. Ctrl+scroll zooms; the middle \
                     mouse button, or Space and the left one, moves the view. A client's picture \
                     is live where the desktop allows it (Hyprland, Sway); elsewhere it's a \
                     portrait.",
                )
                .child(self.toolbar(&places, window, cx))
                .child(
                    column(size::S8)
                        .child(self.canvas(&places, &numbers, window, cx))
                        .child(self.strip(&places, window, cx))
                        .children(self.unplaced(&without, window, cx)),
                )
        });
        column(size::SECTION_GAP)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, ev, window, cx| this.space(ev, window, cx)))
            .capture_key_up(cx.listener(|this, ev: &KeyUpEvent, _, cx| {
                if ev.keystroke.key == "space" && this.space {
                    this.space = false;
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, ev, window, cx| this.key(ev, window, cx)))
            .on_mouse_move(cx.listener(|this, ev, _, cx| this.moved(ev, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.let_go(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.let_go(cx)),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| this.stop_pan(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| this.stop_pan(cx)),
            )
            .children(drawn)
            .child(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size as sized;

    const ALL: Rect = Rect {
        x: 0,
        y: 0,
        w: 3840,
        h: 2160,
    };

    #[test]
    fn a_point_goes_there_and_back() {
        let scale = Scale::new(ALL, sized(px(800.), px(440.))).unwrap();
        let there = point(scale.x(1920), scale.y(540));
        assert_eq!(scale.back(there), (1920, 540));
    }

    #[test]
    fn fit_shows_the_previews_with_little_around() {
        let tiles = [
            Rect::new((2880, 0), (480, 270)),
            Rect::new((3360, 0), (480, 270)),
            Rect::new((3360, 270), (480, 270)),
        ];
        let area = fitted(ALL, &tiles, px(800.));
        // All of them, and nothing outside of the monitor.
        assert!(tiles.iter().all(|t| area.with(t) == area));
        assert_eq!(ALL.with(&area), ALL);
        // They fill it one way, but for the margin.
        assert!(540. / area.h as f32 > 0.8 || 960. / area.w as f32 > 0.85);
        assert_eq!(fitted(ALL, &[], px(800.)), ALL);
    }

    #[test]
    fn a_row_of_previews_has_a_low_canvas() {
        let row: Vec<Rect> = (0..5)
            .map(|i| Rect::new((i * 480, 0), (480, 270)))
            .collect();
        let high = height_for(fitted(ALL, &row, px(800.)), px(800.));
        assert_eq!(high, size::LAYOUT_MIN_H);
    }

    #[test]
    fn what_is_shown_stays_on_the_desktop() {
        let at = |x, y| within(ALL, (x, y), (1000, 500));
        assert_eq!(at(0, 0), Rect::new((0, 0), (1000, 500)));
        assert_eq!(at(9999, 1080), Rect::new((2840, 830), (1000, 500)));
        // More than there is, one way.
        assert_eq!(within(ALL, (0, 0), (1000, 2360)).y, -100);
    }

    #[test]
    fn a_row_of_faces_ends_before_the_next_tile() {
        for w in [28., 37., 60., 90., 300.] {
            let w = px(w);
            let side = face_long(w);
            let long = face_step(w, side, 3) * 2. + side;
            assert!(long <= w - size::S8 + px(0.01), "{w:?}: {long:?}");
        }
        // With room, they're side by side.
        assert_eq!(face_step(px(90.), px(24.), 3), px(26.));
        assert_eq!(face_step(px(37.), size::LAYOUT_FACE_MIN, 1), px(14.));
    }

    #[test]
    fn faces_go_where_they_cover_nothing() {
        let tile = Rect::new((0, 270), (480, 270));
        let under = Rect::new((0, 540), (480, 270));
        let over = Rect::new((0, 0), (480, 270));
        assert_eq!(faces_go(tile, &[], ALL, 100), Faces::Under);
        assert_eq!(faces_go(tile, &[under], ALL, 100), Faces::Over);
        assert_eq!(faces_go(tile, &[under, over], ALL, 100), Faces::On);
        let last = Rect::new((0, 1890), (480, 270));
        assert_eq!(faces_go(last, &[], ALL, 100), Faces::Over);
        // Those of the one above are in the gap already.
        let above = Rect::new((0, 1500), (480, 270));
        assert_eq!(faces_go(above, &[last], ALL, 100), Faces::Under);
        assert_eq!(faces_go(last, &[above], ALL, 100), Faces::On);
    }
}
