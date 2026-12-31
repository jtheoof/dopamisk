//! Where the notifications are, drawn: the monitor they show on, to scale,
//! with the first of them to drag, those that would come after it and the
//! previews. What it changes is `[alerts.popup]`: see [`place`].

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, App, Bounds, Context, CursorStyle, Entity, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, Role,
    SharedString, Subscription, WeakEntity, Window,
};

use super::place;
use super::Alerts;
use crate::alerts::rules::PopupSettings;
use crate::config::DisplayMode;
use crate::eve_monitor::{self, Desk};
use crate::panel::kit::{column, frame, row, Checkbox, Cut, HelpIcon};
use crate::panel::layer;
use crate::panel::screens::display::layout::Layout;
use crate::panel::screens::monitor_canvas::{
    height_for, is_drag, says_monitor, says_where, snap_lines, Scale, SNAP,
};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::preview_layout::{self, Guides, Monitor, Rect, Spot};

/// How often the desktop is asked which monitor EVE is on, while it's seen.
const LOOK: Duration = Duration::from_secs(2);
/// One is shown at its place once the arrow keys rest this long.
const RESTED: Duration = Duration::from_millis(300);
/// How much of the first one's ink those after it have.
const FAINTER: [f32; 4] = [1., 0.6, 0.4, 0.25];
/// How much of that their fill has: at rest, under the pointer and held.
const FILL: [f32; 3] = [0.6, 0.8, 1.];
/// Their hover, for each of them.
const STACK: &str = "alerts-stack";
/// How much of their ink the previews' edges have: they're only to see where
/// there's room.
const FAINT: f32 = 0.4;

/// It's being dragged.
struct Held {
    /// What the settings are if it's dropped now.
    popup: PopupSettings,
    /// The monitor it's drawn on: it stays, wherever EVE goes meanwhile.
    on: Monitor,
    /// From its corner to the pointer, on the desktop.
    grip: Spot,
    guides: Guides,
}

pub struct OnScreen {
    alerts: WeakEntity<Alerts>,
    shared: Shared,
    /// Where the previews are, once it was seen.
    previews: Option<Entity<Layout>>,
    /// None until the desktop answered.
    desk: Option<Desk>,
    visible: bool,
    looking: bool,
    snap: bool,
    /// Where the canvas was drawn.
    room: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    /// The mouse went down on it, and didn't move yet.
    press: Option<Point<Pixels>>,
    held: Option<Held>,
    /// Counts the moves by key, to show the last.
    moves: usize,
    _subs: Vec<Subscription>,
}

impl OnScreen {
    pub fn new(alerts: WeakEntity<Alerts>, shared: &Shared, cx: &mut Context<Self>) -> Self {
        OnScreen {
            alerts,
            shared: shared.clone(),
            previews: None,
            desk: None,
            visible: false,
            looking: false,
            snap: true,
            room: Rc::default(),
            focus: cx.focus_handle(),
            press: None,
            held: None,
            moves: 0,
            _subs: vec![
                cx.observe(&shared.store, |_, _, cx| cx.notify()),
                cx.observe(&layer::screens(cx), |_, _, cx| cx.notify()),
            ],
        }
    }

    pub fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if !visible {
            self.cancel(cx);
        }
        // Nothing is drawn where they can't be shown.
        let visible = visible && layer::screens(cx).read(cx).supported() != Some(false);
        if visible && self.previews.is_none() {
            let shared = self.shared.clone();
            let previews = cx.new(|cx| Layout::new(&shared, cx));
            self._subs
                .push(cx.observe(&previews, |_, _, cx| cx.notify()));
            self.previews = Some(previews);
        }
        if let Some(previews) = &self.previews {
            previews.update(cx, |p, cx| p.shown(visible, cx));
        }
        if visible && !self.looking {
            self.look(cx);
        }
    }

    /// Ask the desktop, again and again while it's seen.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = true;
        cx.spawn(async move |this, cx| loop {
            let desk = cx.background_spawn(async { eve_monitor::desk() }).await;
            let go_on = this.update(cx, |s, cx| {
                if s.desk.as_ref() != Some(&desk) {
                    s.desk = Some(desk);
                    cx.notify();
                }
                s.looking = s.visible;
                s.looking
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
            cx.background_executor().timer(LOOK).await;
        })
        .detach();
    }

    /// The settings, as they'd be if it was dropped now.
    pub fn popup<'a>(&'a self, cx: &'a App) -> &'a PopupSettings {
        let held = self.held.as_ref().map(|h| &h.popup);
        held.unwrap_or(&self.shared.config(cx).alerts.popup)
    }

    /// The monitor they show on now.
    fn monitor(&self, cx: &App) -> Option<Monitor> {
        if let Some(held) = &self.held {
            return Some(held.on.clone());
        }
        let chosen = &self.shared.config(cx).alerts.popup.screen;
        let name = match chosen {
            Some(name) => Some(name),
            None => self.desk.as_ref()?.eves.as_ref(),
        };
        let screens = layer::screens(cx).read(cx);
        let name = &screens.pick(name.map(String::as_str))?.name;
        screens.monitors().into_iter().find(|m| m.name == *name)
    }

    /// What bars leave of it.
    fn left_of(&self, on: &Monitor) -> Rect {
        let desk = self.desk.as_ref();
        let taken = desk.and_then(|d| d.taken.get(&on.name).copied());
        place::left_of(on.rect, taken.unwrap_or_default())
    }

    /// The most that the distances can be there.
    pub fn most(&self, cx: &App) -> Option<(u32, u32)> {
        let on = self.monitor(cx)?;
        Some(place::most(self.left_of(&on)))
    }

    /// The previews on that monitor, as big as they are.
    fn previews(&self, on: &Monitor, cx: &App) -> Vec<Rect> {
        let config = self.shared.config(cx);
        let are_on = config.show_previews && config.display_mode == DisplayMode::Previews;
        let Some(previews) = self.previews.as_ref().filter(|_| are_on) else {
            return Vec::new();
        };
        let layout = previews.read(cx);
        let size = layout.size(cx);
        let there = layout.places(cx).0.into_iter().filter_map(|p| {
            let its = preview_layout::monitor_of(&layout.monitors, p.at, size)?;
            let tile = Rect::new(p.at, size);
            (its.name == on.name).then(|| place::onto(tile, its.rect, on.rect))
        });
        there.collect()
    }

    fn scale(&self, on: &Monitor) -> Option<Scale> {
        let width = self.room.get().size.width;
        let room = gpui::size(width, height_for(on.rect, width));
        (width > Pixels::ZERO).then(|| Scale::new(on.rect, room))?
    }

    // ---- moving it --------------------------------------------------------

    /// Keep where it is now, in the config.
    fn keep(&self, popup: &PopupSettings, cx: &mut Context<Self>) {
        let (spot, side, edge) = (popup.spot, popup.side, popup.edge);
        let set = move |p: &mut PopupSettings| (p.spot, p.side, p.edge) = (spot, side, edge);
        let _ = self.alerts.update(cx, |a, cx| {
            a.set_alerts(move |a| set(&mut a.popup), cx);
        });
        cx.notify();
    }

    fn show_one(&self, cx: &mut Context<Self>) {
        let _ = self.alerts.update(cx, |a, cx| a.show_sample(cx));
    }

    /// The one at the old place goes: it may be over the canvas, and would open
    /// anew at each step.
    fn hide_one(&self, cx: &mut Context<Self>) {
        let _ = self.alerts.update(cx, |a, cx| {
            a.popups.update(cx, |p, cx| p.hide_sample(cx));
        });
    }

    fn pressed(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // For Escape.
        window.focus(&self.focus, cx);
        cx.stop_propagation();
        self.press = Some(ev.position);
        cx.notify();
    }

    fn moved(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        // Let go of outside the window.
        if ev.pressed_button != Some(MouseButton::Left) {
            return self.let_go(cx);
        }
        let Some(on) = self.monitor(cx) else { return };
        let Some(scale) = self.scale(&on) else { return };
        let (room, origin) = (self.left_of(&on), self.room.get().origin);
        let on_desktop = |at: Point<Pixels>| scale.back(at - origin);
        if let Some(from) = self.press {
            if !is_drag(from, ev.position) {
                return;
            }
            self.press = None;
            self.hide_one(cx);
            let popup = place::within(self.popup(cx), room);
            let (at, from) = (place::first(&popup, room), on_desktop(from));
            self.held = Some(Held {
                popup,
                on: on.clone(),
                grip: (from.0 - at.x, from.1 - at.y),
                guides: Guides::default(),
            });
        }
        let snaps = self.snap && !ev.modifiers.alt;
        let others = self.previews(&on, cx);
        let Some(held) = &mut self.held else { return };
        let to = on_desktop(ev.position);
        let at = room.keep((to.0 - held.grip.0, to.1 - held.grip.1), place::CARD);
        let (at, guides) = match snaps {
            true => {
                let near = (SNAP / scale.by).round() as i32;
                preview_layout::snap(Rect::new(at, place::CARD), &others, room, near)
            }
            false => (at, Guides::default()),
        };
        place::put(&mut held.popup, at, room);
        held.guides = guides;
        cx.notify();
    }

    /// It's where it's to be: one shows there.
    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.press = None;
        if let Some(held) = self.held.take() {
            self.keep(&held.popup, cx);
            self.show_one(cx);
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.press.take().is_some() | self.held.take().is_some();
        if was {
            cx.notify();
        }
        was
    }

    fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let (key, with) = (ev.keystroke.key.as_str(), &ev.keystroke.modifiers);
        if with.control || with.alt || with.platform {
            return;
        }
        if frame::is_press(ev) {
            cx.stop_propagation();
            if !ev.is_held && self.held.is_none() {
                self.show_one(cx);
            }
            return;
        }
        let step = if with.shift { 10 } else { 1 };
        let (x, y) = match key {
            "left" => (-step, 0),
            "right" => (step, 0),
            "up" => (0, -step),
            "down" => (0, step),
            "escape" => {
                if self.cancel(cx) {
                    cx.stop_propagation();
                }
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        let Some(on) = self.monitor(cx).filter(|_| self.held.is_none()) else {
            return;
        };
        let (room, mut popup) = (self.left_of(&on), self.popup(cx).clone());
        let at = place::first(&popup, room);
        place::put(&mut popup, (at.x + x, at.y + y), room);
        self.hide_one(cx);
        self.keep(&popup, cx);
        // A window opens at each new place: not all along the way.
        self.moves += 1;
        let last = self.moves;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESTED).await;
            let _ = this.update(cx, |s, cx| {
                if s.moves == last {
                    s.show_one(cx);
                }
            });
        })
        .detach();
    }

    // ---- drawing ----------------------------------------------------------

    fn toolbar(&self, on: Option<&Monitor>, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let t = tokens(window, cx);
        let view = cx.entity();
        let mut help = String::from(
            "Notifications line up with the previews, and with the edges and the middle of the \
             monitor. Hold Alt to place them freely. The arrow keys move them by a pixel, or by \
             10 with Shift.",
        );
        if self.desk.as_ref().is_some_and(|d| d.is_silent) {
            help += " This desktop doesn't tell where its panels are, so a notification beside \
                     one can be a little off.";
        }
        div()
            .flex()
            .items_center()
            .gap(size::S16)
            .min_h(size::FORM_ROW)
            .child(
                row()
                    .child(
                        Checkbox::new("alerts-snap")
                            .label("Snap")
                            .checked(self.snap)
                            .on_change(move |on, _, cx| {
                                view.update(cx, |s, cx| {
                                    s.snap = on;
                                    cx.notify();
                                })
                            }),
                    )
                    .child(HelpIcon::new("alerts-snap-help", help)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_end()
                    .text_size(text::BODY)
                    .text_color(color(t.text_secondary))
                    .child(div().truncate().children(on.map(says_monitor))),
            )
    }

    /// The first one and those after it, to take hold of.
    fn stack(
        &self,
        room: Rect,
        scale: Scale,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let popup = self.popup(cx);
        let boxes = place::stack(popup, room);
        let all = boxes.iter().copied().reduce(|a, b| a.with(&b));
        let all = all.unwrap_or(place::first(popup, room));
        let is_held = self.held.is_some();
        let is_down = is_held || self.press.is_some();
        let [rest, hover, down] = FILL;
        let cards = boxes.into_iter().zip(FAINTER).map(|(at, ink)| {
            let fill = move |of: f32| color(t.primary).opacity(ink * of);
            div()
                .absolute()
                .left(scale.long(at.x - all.x))
                .top(scale.long(at.y - all.y))
                .w(scale.long(at.w))
                .h(scale.long(at.h))
                .bg(fill(if is_down { down } else { rest }))
                .when(!is_down, |d| {
                    d.group_hover(STACK, move |s| s.bg(fill(hover)))
                })
                .border(size::LINE)
                .border_color(color(t.primary).opacity(ink))
        });
        let cards: Vec<_> = cards.collect();
        scale
            .put(all)
            .id("alerts-place")
            .group(STACK)
            .role(Role::Button)
            .aria_label(SharedString::from(format!(
                "Notifications: {}. The arrow keys move them",
                place::says(popup)
            )))
            .track_focus(&self.focus.clone().tab_index(0).tab_stop(true))
            .cursor(match is_held {
                true => CursorStyle::ClosedHand,
                false => CursorStyle::OpenHand,
            })
            .children(cards)
            .when(frame::shows_ring(&self.focus, window), |d| {
                d.child(frame::focus_ring(Cut::None, color(t.border_primary)))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev, window, cx| this.pressed(ev, window, cx)),
            )
            .on_key_down(cx.listener(|this, ev, _, cx| this.key(ev, cx)))
    }

    /// Beside them, on the side away from the edge.
    fn where_held(&self, room: Rect, scale: Scale, window: &Window, cx: &App) -> Option<gpui::Div> {
        let held = self.held.as_ref()?;
        let stack = place::stack(&held.popup, room);
        let all = stack.into_iter().reduce(|a, b| a.with(&b))?;
        let tip = says_where(place::says(&held.popup), &tokens(window, cx));
        let tip = match held.popup.spot.is_bottom() {
            true => tip.top(scale.y(all.y) - size::S8 - size::CHECK_ROW),
            false => tip.top(scale.y(all.bottom()) + size::S8),
        };
        // Towards the middle, for the words to be on the canvas.
        Some(match all.x + all.w / 2 > room.x + room.w / 2 {
            true => tip.right(self.room.get().size.width - scale.x(all.right())),
            false => tip.left(scale.x(all.x)),
        })
    }

    fn canvas(
        &self,
        on: Option<&Monitor>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let (view, room) = (cx.entity(), self.room.clone());
        let is_busy = self.press.is_some() || self.held.is_some();
        let measure = gpui::canvas(
            {
                let (view, room) = (view.entity_id(), room.clone());
                move |bounds, _, cx| {
                    // Scrolling moves it, which changes nothing in it.
                    if room.replace(bounds).size != bounds.size {
                        cx.defer(move |cx| cx.notify(view));
                    }
                }
            },
            move |_, _, window, _| {
                if !is_busy {
                    return;
                }
                // Wherever the pointer goes meanwhile.
                let to = view.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() {
                        to.update(cx, |s, cx| s.moved(ev, cx));
                    }
                });
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() && ev.button == MouseButton::Left {
                        view.update(cx, |s, cx| s.let_go(cx));
                    }
                });
            },
        );
        let mut inside: Vec<gpui::AnyElement> = Vec::new();
        let width = self.room.get().size.width;
        let high = on.map_or(size::LAYOUT_MIN_H, |on| height_for(on.rect, width));
        if let Some((on, scale)) = on.and_then(|on| Some((on, self.scale(on)?))) {
            let left = self.left_of(on);
            let monitor = scale.put(on.rect);
            inside.push(
                monitor
                    .bg(color(t.map_background))
                    .border(size::LINE)
                    .border_color(color(t.border_field))
                    .into_any_element(),
            );
            inside.extend(self.previews(on, cx).into_iter().map(|at| {
                scale
                    .put(at)
                    .bg(color(t.surface_raised))
                    .border(size::LINE)
                    .border_color(color(t.text_secondary).opacity(FAINT))
                    .into_any_element()
            }));
            if let Some(held) = &self.held {
                let lines = snap_lines(held.guides, Some(left), scale, &t);
                inside.extend(lines.into_iter().map(IntoElement::into_any_element));
            }
            inside.push(self.stack(left, scale, window, cx).into_any_element());
            let says = self.where_held(left, scale, window, cx);
            inside.extend(says.map(IntoElement::into_any_element));
        }
        div()
            .relative()
            .w_full()
            .h(high)
            .overflow_hidden()
            .bg(color(t.surface_sunken))
            .child(measure.absolute().size_full())
            .children(inside)
    }
}

impl Render for OnScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.monitor(cx);
        column(size::S4)
            .pb(size::S4)
            .child(self.toolbar(on.as_ref(), window, cx))
            .child(self.canvas(on.as_ref(), window, cx))
    }
}
