//! The dock: the sidebar as a narrow bar of icons along an edge of a
//! screen, as EVE's Neocom (docs/design.md, Dock). It opens, focuses and
//! closes the features' windows and Dopamisk's own, "Settings".
//!
//! Tiled and maximized windows make room for it, unless `reserve` is off.
//! It lies over the others, the full screen game included: they keep their
//! place and size, and so do the previews, but Sway shifts floating windows
//! a little to keep them at the same place in the room left. It never takes
//! the keyboard. See [`layer`](super::layer).
//!
//! The features' icons are dragged along it to put them in another order,
//! which the sidebar has as well: see [`order`](super::order). Settings'
//! stays last. The right button puts one back while it's dragged, as there's
//! no Escape without the keyboard, and so does letting go of it off the bar.
//!
//! [`Panel::sync_dock`] opens, moves or closes it to match the config and
//! the screens connected, and is called whenever either changes.

use std::time::Duration;

use gpui::layer_shell::Anchor;
use gpui::{
    canvas, div, point, prelude::*, AnyWindowHandle, App, Bounds, ClickEvent, Context, CursorStyle,
    DispatchPhase, Edges, Entity, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, SharedString, Window, WindowId, WindowKind,
};
use gpui_component::Icon;

use super::app::{Mode, Panel};
use super::chrome::{over_corner, say_news};
use super::kit::{icons, tooltip_beside};
use super::layer;
use super::theme::{color, font, size, tokens};
use super::windows::FeatureId;
use crate::config::DockSide;
use crate::feed::News;

/// How long after the compositor closed the dock to try again: its screen
/// may be back, with nothing else to say so.
const RETRY: Duration = Duration::from_secs(1);

/// Where a dock is, or should be.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    screen: String,
    side: DockSide,
    /// Whether other windows make room for it.
    reserve: bool,
}

/// The dock's window, while there's one.
#[derive(Default)]
pub struct Dock {
    window: Option<AnyWindowHandle>,
    /// Where it is, or is being opened.
    at: Option<Spot>,
    opening: bool,
    retrying: bool,
}

/// What an icon opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Feature(FeatureId),
    /// Dopamisk's own window, with its screens.
    Settings,
}

/// An icon of the bar.
struct Item {
    entry: Entry,
    title: SharedString,
    icon: Icon,
    news: News,
}

impl Panel {
    /// Whether there's a dock, now or as soon as a screen is there for it:
    /// a way back to the windows, so closing them doesn't quit.
    pub fn has_dock(&self, cx: &App) -> bool {
        !matches!(self.mode, Mode::Window(_))
            && self.shared.config(cx).dock.side != DockSide::Off
            && layer::screens(cx).read(cx).supported() == Some(true)
    }

    /// Open, move or close the dock, if it isn't as it should be.
    pub fn sync_dock(&mut self, cx: &mut Context<Self>) {
        if self.dock.opening {
            // Looked at again once it's open.
            return;
        }
        let spot = self.has_dock(cx).then(|| {
            let dock = &self.shared.config(cx).dock;
            let screens = layer::screens(cx).read(cx);
            screens.pick(dock.monitor.as_deref()).map(|s| Spot {
                screen: s.name.clone(),
                side: dock.side,
                reserve: dock.reserve,
            })
        });
        let spot = spot.flatten();
        if spot == self.dock.at {
            return;
        }
        self.dock.at = None;
        if let Some(window) = self.dock.window.take() {
            // Closing a window tells the panel, which is being updated now.
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
        if let Some(spot) = spot {
            self.open_dock(spot, cx);
        }
    }

    fn open_dock(&mut self, spot: Spot, cx: &mut Context<Self>) {
        let Some(screen) = layer::display(&spot.screen, cx) else {
            // Just gone, or not there yet.
            self.retry_dock(cx);
            return;
        };
        let side = spot.side;
        let edge = match side {
            DockSide::Right => Anchor::RIGHT,
            DockSide::Left | DockSide::Off => Anchor::LEFT,
        };
        let mut options = layer::options(
            "dopamisk-dock",
            screen,
            Anchor::TOP | Anchor::BOTTOM | edge,
            // As long as the screen, less the bars that reserve their room.
            // The tooltips have theirs beside it.
            gpui::size(size::DOCK + size::DOCK_TIP, Pixels::ZERO),
            Edges::default(),
        );
        if let (true, WindowKind::LayerShell(shell)) = (spot.reserve, &mut options.kind) {
            // The bar's room alone, not what's beside it.
            shell.exclusive_zone = Some(size::DOCK);
        }
        self.dock.at = Some(spot);
        self.dock.opening = true;
        let panel = cx.entity();
        let opened = cx.open_window(options, move |window, cx| {
            cx.new(|cx| Bar::new(panel, side, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |panel, cx| {
                panel.dock.opening = false;
                match opened {
                    Ok(window) => panel.dock.window = Some(window.into()),
                    Err(e) => {
                        eprintln!("Panel: couldn't open the dock: {e}");
                        panel.dock.at = None;
                        panel.retry_dock(cx);
                        return;
                    }
                }
                // The config or the screens may have changed meanwhile.
                panel.sync_dock(cx);
            });
        })
        .detach();
    }

    /// Whether the window closed was the dock: its screen went.
    pub fn dock_closed(&mut self, id: WindowId, cx: &mut Context<Self>) -> bool {
        if self.dock.window.map(|w| w.window_id()) != Some(id) {
            return false;
        }
        self.dock.window = None;
        self.dock.at = None;
        self.retry_dock(cx);
        true
    }

    fn retry_dock(&mut self, cx: &mut Context<Self>) {
        if self.dock.retrying {
            return;
        }
        self.dock.retrying = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RETRY).await;
            let _ = this.update(cx, |panel, cx| {
                panel.dock.retrying = false;
                panel.sync_dock(cx);
            });
        })
        .detach();
    }

    /// The icons, from the top down.
    fn dock_items(&self, cx: &App) -> Vec<Item> {
        let features = self.ordered_features(cx).into_iter().map(|f| Item {
            entry: Entry::Feature(f.id),
            title: f.screen.title(cx),
            icon: f.screen.icon(),
            news: f.screen.news(cx),
        });
        let settings = Item {
            entry: Entry::Settings,
            title: "Settings".into(),
            icon: Icon::new(icons::GEAR),
            news: News::default(),
        };
        features.chain([settings]).collect()
    }

    fn window_of(&self, entry: Entry) -> Option<AnyWindowHandle> {
        match entry {
            Entry::Feature(i) => self.feature(i).and_then(|f| f.window()),
            Entry::Settings => self.window,
        }
    }

    /// An icon clicked: open its window, focus it if it's open, or close
    /// it if it has the focus already.
    fn press(&mut self, entry: Entry, cx: &mut Context<Self>) {
        let window = self.window_of(entry);
        let Some(window) = window.filter(|w| cx.active_window() == Some(*w)) else {
            match entry {
                Entry::Feature(i) => self.open_feature(i, cx),
                Entry::Settings => self.open_window(cx),
            }
            return;
        };
        let panel = cx.entity();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                panel.update(cx, |panel, cx| match entry {
                    Entry::Feature(i) => panel.close_feature(i, window, cx),
                    Entry::Settings => panel.close(window, cx),
                })
            });
        });
    }
}

/// An icon with the left button down on it: it's dragged once the pointer has
/// gone far enough, else it's pressed when the button comes up.
struct Held {
    entry: Entry,
    /// Its place in the order.
    from: usize,
    /// How many can be dragged.
    count: usize,
    /// Where the button went down, and where the pointer is.
    down: Point<Pixels>,
    now: Point<Pixels>,
    dragged: bool,
    /// Whether the pointer is well off the bar: it goes back if it's let go of.
    off: bool,
}

impl Held {
    fn move_to(&mut self, now: Point<Pixels>, off: bool) {
        (self.now, self.off) = (now, off);
        self.dragged |= (now - self.down).magnitude() >= f64::from(size::S4);
    }

    /// Its top, from the first one's: it stays among those that move, and
    /// where it was while the pointer is off the bar.
    fn top(&self) -> Pixels {
        let last = size::DOCK * self.count.saturating_sub(1) as f32;
        let home = size::DOCK * self.from as f32;
        if self.off {
            return home;
        }
        let top = home + self.now.y - self.down.y;
        top.clamp(Pixels::ZERO, last)
    }

    /// The place it's over: where it goes when it's let go of.
    fn to(&self) -> usize {
        (self.top() / size::DOCK).round() as usize
    }
}

/// The dock's view: the bar against its edge of the screen, and beside it
/// the room where the name of the icon under the pointer shows, which is
/// see-through and lets clicks by.
struct Bar {
    panel: Entity<Panel>,
    side: DockSide,
    /// The icon under the pointer, or the last one that was: see `item`.
    over: Option<Entry>,
    held: Option<Held>,
    /// The window's height that its input region was set for.
    region: Pixels,
    _subs: Vec<gpui::Subscription>,
}

impl Bar {
    fn new(
        panel: Entity<Panel>,
        side: DockSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = &panel.read(cx).shared;
        let (happened, store) = (shared.happened.clone(), shared.store.clone());
        let subs = vec![
            cx.observe(&panel, |_, _, cx| cx.notify()),
            cx.observe(&happened, |_, _, cx| cx.notify()),
            // What an Intel window shows, which its number goes by, and the
            // icons' order.
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe_window_bounds(window, |bar, window, _| bar.keep_to_bar(window)),
        ];
        let mut bar = Bar {
            panel,
            side,
            over: None,
            held: None,
            region: Pixels::ZERO,
            _subs: subs,
        };
        bar.keep_to_bar(window);
        bar
    }

    /// Take the pointer on the bar, not on what's see-through.
    fn keep_to_bar(&mut self, window: &mut Window) {
        let view = window.viewport_size();
        if view.height == self.region {
            return;
        }
        self.region = view.height;
        window.set_input_region(Some(&[self.bounds(window)]));
    }

    /// Where the bar is in its window.
    fn bounds(&self, window: &Window) -> Bounds<Pixels> {
        let view = window.viewport_size();
        let x = match self.side {
            DockSide::Right => view.width - size::DOCK,
            DockSide::Left | DockSide::Off => Pixels::ZERO,
        };
        Bounds {
            origin: point(x, Pixels::ZERO),
            size: gpui::size(size::DOCK, view.height),
        }
    }

    fn press(&mut self, entry: Entry, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| panel.press(entry, cx));
    }

    /// The left button went down on an icon.
    fn hold(&mut self, entry: Entry, at: Point<Pixels>, cx: &mut Context<Self>) {
        let panel = self.panel.read(cx);
        let features = panel.ordered_features(cx);
        let from = (features.iter()).position(|f| Entry::Feature(f.id) == entry);
        let Some(from) = from else {
            // It can't be dragged: nothing to wait for. The release is
            // dropped: it would close the window just raised.
            self.press(entry, cx);
            return;
        };
        self.held = Some(Held {
            entry,
            from,
            count: features.len(),
            down: at,
            now: at,
            dragged: false,
            off: false,
        });
        cx.notify();
    }

    fn pointer(&mut self, ev: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let bar = self.bounds(window);
        // Some way beside it, for a hand that isn't steady.
        let x = ev.position.x;
        let off = x < bar.left() - size::DOCK || x >= bar.right() + size::DOCK;
        let Some(held) = &mut self.held else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            // It came up where we weren't told.
            self.let_go(cx);
            return;
        }
        held.move_to(ev.position, off);
        if held.dragged {
            cx.notify();
        }
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        let Some(held) = self.held.take() else { return };
        if held.dragged {
            let (from, to) = (held.from, held.to());
            self.panel
                .update(cx, |panel, cx| panel.move_feature(from, to, cx));
        } else {
            self.press(held.entry, cx);
        }
        self.let_go(cx);
    }

    /// Put what's dragged back, if something is.
    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.held = None;
        cx.notify();
    }

    /// Follows the pointer wherever it goes with the button down, off the bar
    /// as well.
    fn follow(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = cx.entity();
        let dragged = self.held.as_ref().is_some_and(|h| h.dragged);
        let paint = move |_, _, window: &mut Window, _: &mut App| {
            if dragged {
                window.set_window_cursor_style(CursorStyle::ClosedHand);
            }
            let moved = bar.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    moved.update(cx, |bar, cx| bar.pointer(ev, window, cx));
                }
            });
            let left = bar.clone();
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    left.update(cx, |bar, cx| {
                        if bar.held.is_some() {
                            bar.let_go(cx);
                        }
                    });
                }
            });
            let other = bar.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.button != MouseButton::Left {
                    other.update(cx, |bar, cx| {
                        if bar.held.is_some() {
                            bar.let_go(cx);
                            cx.stop_propagation();
                        }
                    });
                }
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                    bar.update(cx, |bar, cx| bar.release(cx));
                }
            });
        };
        canvas(|_, _, _| {}, paint).absolute().size_full()
    }

    fn item(
        &self,
        Item {
            entry,
            title,
            icon,
            news,
        }: Item,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let of = self.panel.read(cx).window_of(entry);
        let open = of.is_some();
        let front = open && cx.active_window() == of;
        let right = self.side == DockSide::Right;
        // Once the pointer has left the dock, gpui still goes by where it
        // last was, and says that icon is under it.
        let hovered = window.is_window_hovered() && self.held.is_none();
        let held = self.held.as_ref().filter(|h| h.entry == entry);
        let (held, dragged) = (held.is_some(), held.is_some_and(|h| h.dragged));
        let name = say_news(&title, news);
        gpui_base::Button::new(title)
            .accessibility_label(name.clone())
            .selected(open)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w_full()
            .h(size::DOCK - size::S4)
            .cursor_pointer()
            .text_color(color(if front || held { t.text_strong } else { t.text }))
            .when(front, |b| b.bg(color(t.selected)))
            // Stronger where `pressed` would look as `selected` does.
            .when(held, |b| {
                b.bg(color(if front || dragged {
                    t.primary_hover
                } else {
                    t.pressed
                }))
            })
            .when(hovered && !front, |b| b.hover(|s| s.bg(color(t.hover))))
            .when(open, |b| {
                let bar = div().absolute().top_0().bottom_0().w(size::LINE);
                let bar = if right { bar.right_0() } else { bar.left_0() };
                b.child(bar.bg(color(t.selected_bar)))
            })
            .child(over_corner(icon.size(size::NAV_ICON), news, &t))
            .when(hovered && self.over == Some(entry), |b| {
                let tip = div().absolute().top_0().bottom_0().flex().items_center();
                let beside = size::DOCK + size::S8;
                let tip = if right {
                    tip.right(beside)
                } else {
                    tip.left(beside)
                };
                b.child(tip.child(tooltip_beside(name, right, window, cx)))
            })
            .on_hover(cx.listener(move |bar, on: &bool, _, cx| {
                let over = match (*on, bar.over) {
                    (true, _) => Some(entry),
                    // The next icon may have said so first.
                    (false, over) => over.filter(|o| *o != entry),
                };
                if over != bar.over {
                    bar.over = over;
                    cx.notify();
                }
            }))
            // Not `on_click`, whose clicks here are a screen reader's: what
            // can be dragged is pressed on release, the rest at once.
            .capture_any_mouse_down(cx.listener(move |bar, ev: &MouseDownEvent, _, cx| {
                if ev.button == MouseButton::Left {
                    bar.hold(entry, ev.position, cx);
                }
            }))
            .on_click(cx.listener(move |bar, ev: &ClickEvent, _, cx| {
                if !matches!(ev, ClickEvent::Mouse(_)) {
                    bar.press(entry, cx);
                }
            }))
    }
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let right = self.side == DockSide::Right;
        let mut bar = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .gap(size::S4)
            .w(size::DOCK)
            .h_full()
            .py(size::S4)
            .bg(color(t.surface_raised))
            .border_color(color(t.border_field))
            .map(|d| {
                if right {
                    d.border_l_1()
                } else {
                    d.border_r_1()
                }
            })
            // Nothing to do here, and nothing for what's behind.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.follow(cx));
        let mut items = self.panel.read(cx).dock_items(cx);
        let dragged = self.held.as_ref().filter(|h| h.dragged);
        // The others make room for it: its place is left empty, and it's
        // over them, where the pointer is.
        let mut over = None;
        if let Some(held) = dragged.filter(|h| h.from < items.len()) {
            let item = items.remove(held.from);
            over = Some((held.to(), held.top(), item));
        }
        for (i, item) in items.into_iter().enumerate() {
            if over.as_ref().is_some_and(|(to, ..)| *to == i) {
                bar = bar.child(div().flex_none().h(size::DOCK - size::S4));
            }
            // Dopamisk's own is apart from the features.
            if item.entry == Entry::Settings {
                bar = bar.child(div().flex_none().h(size::LINE).bg(color(t.divider)));
            }
            bar = bar.child(self.item(item, window, cx));
        }
        if let Some((_, top, item)) = over {
            let top = size::S4 + top;
            let item = self.item(item, window, cx);
            bar = bar.child(div().absolute().left_0().right_0().top(top).child(item));
        }
        div()
            .relative()
            .size_full()
            .flex()
            .when(right, |d| d.justify_end())
            .font_family(font(cx))
            .child(bar)
            // Once the pointer has left the dock, gpui still goes by where it
            // last was: what's there would look hovered.
            .when(!window.is_window_hovered(), |d| {
                d.child(div().absolute().inset_0().occlude())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The third of four, with the pointer `by` places from where the button
    /// went down.
    fn third(by: f32) -> Held {
        let down = point(size::S24, size::S24);
        let mut held = Held {
            entry: Entry::Settings,
            from: 2,
            count: 4,
            down,
            now: down,
            dragged: false,
            off: false,
        };
        held.move_to(down + point(Pixels::ZERO, size::DOCK * by), false);
        held
    }

    #[test]
    fn an_icon_goes_where_most_of_it_is() {
        assert_eq!(third(0.4).to(), 2);
        assert_eq!(third(0.6).to(), 3);
        assert_eq!(third(-0.4).to(), 2);
        assert_eq!(third(-1.6).to(), 0);
    }

    #[test]
    fn an_icon_stays_among_those_that_move() {
        assert_eq!((third(9.).to(), third(9.).top()), (3, size::DOCK * 3.));
        assert_eq!((third(-9.).to(), third(-9.).top()), (0, Pixels::ZERO));
    }

    #[test]
    fn an_icon_goes_back_off_the_bar() {
        let mut held = third(-1.);
        held.move_to(held.now, true);
        assert!(held.dragged && (held.to(), held.top()) == (2, size::DOCK * 2.));
        // And along again once it's back on it.
        held.move_to(held.now, false);
        assert_eq!(held.to(), 1);
    }

    #[test]
    fn a_press_that_shakes_a_little_is_no_drag() {
        assert!(!third(0.05).dragged);
        assert!(third(0.1).dragged);
        // Nor is a drag over once it's back where it began.
        let mut held = third(1.);
        held.move_to(held.down, false);
        assert!(held.dragged && held.to() == held.from);
    }
}
