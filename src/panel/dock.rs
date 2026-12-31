//! The dock: the Main Window's list as a narrow bar of icons along an edge of a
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
//! which the Main Window has as well: see [`order`](super::order). Settings'
//! stays last. The right button puts one back while it's dragged, as there's
//! no Escape without the keyboard, and so does letting go of it off the bar.
//! A right click opens a menu, to lock them, to put them all back, to
//! stop the EVE clients or to quit.
//!
//! It can be only on the workspaces with an EVE client: see
//! [`eve_workspaces`]. On the others its window stays, with nothing in it and
//! no room taken: a new one would come too late after a switch. An icon that
//! was being dragged is back where it was, and the menu closes.
//!
//! [`Panel::sync_dock`] opens, moves or closes it to match the config, the
//! screens connected and where EVE is, and is called whenever one changes.

use std::time::Duration;

#[cfg(unix)]
use futures::{
    future::{select, Either},
    StreamExt as _,
};
use gpui::layer_shell::Anchor;
use gpui::{
    canvas, div, point, prelude::*, AnyWindowHandle, App, Bounds, ClickEvent, Context, CursorStyle,
    DispatchPhase, Edges, Entity, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, SharedString, Size, Task, Window, WindowId, WindowKind,
};
use gpui_component::Icon;

use super::app::{Mode, Panel};
use super::chrome::{over_corner, say_news};
use super::kit::{icons, tooltip_beside, ContextMenu, Groups, MenuItem};
use super::layer;
use super::theme::{color, font, size, tokens};
use super::windows::{FeatureId, Own};
use crate::config::DockSide;
use crate::eve_workspaces::{self, Eve};
use crate::feed::News;

/// How long after the compositor closed the dock to try again: its screen
/// may be back, with nothing else to say so.
const RETRY: Duration = Duration::from_secs(1);
/// How long to wait for the desktop to say where EVE is: the dock shows then.
#[cfg(unix)]
const ANSWER: Duration = Duration::from_secs(2);
/// How often its menu looks whether the pointer has left, twice in a row.
const LEFT: Duration = Duration::from_millis(200);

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
    /// Its menu, while it's open.
    menu: Option<AnyWindowHandle>,
    /// Where EVE is, while the dock is only there.
    eve: Option<EveWatch>,
    /// Whether EVE isn't on the workspace shown: the window is there, with
    /// nothing in it.
    hidden: bool,
}

/// Following the clients from workspace to workspace.
struct EveWatch {
    /// `None` until the desktop answered, a moment after it's asked, or
    /// [`ANSWER`] at most.
    eve: Option<Eve>,
    _told: Task<()>,
}

/// What an icon opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Feature(FeatureId),
    /// Dopamisk's settings.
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
        crate::tray::set_docked(self.has_dock(cx));
        if matches!(self.mode, Mode::Restarted(Some(_))) {
            // The old Dopamisk's is still there: see `wait_for_old`.
            return;
        }
        if self.dock.opening {
            // Looked at again once it's open.
            return;
        }
        self.watch_eve(cx);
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
        let hidden = (spot.as_ref()).is_some_and(|s| !self.dock_belongs(&s.screen));
        if hidden != self.dock.hidden {
            self.dock.hidden = hidden;
            let panel = cx.entity();
            if hidden {
                cx.defer(move |cx| {
                    close_menu(&panel, cx);
                });
            }
            cx.notify();
        }
        if spot == self.dock.at {
            return;
        }
        self.dock.at = None;
        if let Some(window) = self.dock.window.take() {
            // Closing a window tells the panel, which is being updated now.
            let panel = cx.entity();
            cx.defer(move |cx| {
                close_menu(&panel, cx);
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
        if let Some(spot) = spot {
            self.open_dock(spot, cx);
        }
    }

    /// Whether the dock is to be seen on the monitor `screen` now. Hidden, it
    /// still counts as there: see `has_dock`.
    fn dock_belongs(&self, screen: &str) -> bool {
        let Some(watch) = &self.dock.eve else {
            return true;
        };
        let tray = self.tray.is_some() && crate::tray::is_shown();
        match &watch.eve {
            Some(eve) => eve.shows_dock(screen, tray),
            // As it is until that's known: a new one waits, not to flash.
            None => self.dock.window.is_some() && !self.dock.hidden,
        }
    }

    /// Follow the clients while the dock is only where they are.
    #[cfg(unix)]
    fn watch_eve(&mut self, cx: &mut Context<Self>) {
        let wanted = self.has_dock(cx)
            && self.shared.config(cx).dock.only_on_eve_workspaces
            && eve_workspaces::supported();
        if wanted == self.dock.eve.is_some() {
            return;
        }
        self.dock.eve = wanted.then(|| {
            let (send, mut told) = futures::channel::mpsc::unbounded();
            eve_workspaces::spawn(send);
            let late = cx.background_executor().timer(ANSWER);
            EveWatch {
                eve: None,
                _told: cx.spawn(async move |this, cx| {
                    let mut set = |eve| {
                        let _ = this.update(cx, |panel, cx| {
                            if let Some(watch) = &mut panel.dock.eve {
                                watch.eve = Some(eve);
                            }
                            panel.sync_dock(cx);
                        });
                    };
                    match select(told.next(), late).await {
                        Either::Left((Some(eve), _)) => set(eve),
                        // It may still answer.
                        Either::Right(_) => set(Eve::Unknown),
                        Either::Left((None, _)) => {}
                    }
                    while let Some(eve) = told.next().await {
                        set(eve);
                    }
                    // Nobody watches any more.
                    set(Eve::Unknown);
                }),
            }
        });
    }

    #[cfg(not(unix))]
    fn watch_eve(&mut self, _: &mut Context<Self>) {}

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
        let reserve = spot.reserve;
        if let (true, WindowKind::LayerShell(shell)) =
            (reserve && !self.dock.hidden, &mut options.kind)
        {
            // The bar's room alone, not what's beside it.
            shell.exclusive_zone = Some(size::DOCK);
        }
        self.dock.at = Some(spot);
        self.dock.opening = true;
        let panel = cx.entity();
        let opened = cx.open_window(options, move |window, cx| {
            cx.new(|cx| Bar::new(panel, side, reserve, window, cx))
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

    /// Whether the window closed was the dock, as its screen went, or its menu.
    pub fn dock_closed(&mut self, id: WindowId, cx: &mut Context<Self>) -> bool {
        if self.dock.menu.map(|w| w.window_id()) == Some(id) {
            self.dock.menu = None;
            cx.notify();
            return true;
        }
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
            Entry::Settings => self.own_window(Own::Settings),
        }
    }

    /// An icon clicked: open its window, focus it if it's open, or close
    /// it if it has the focus already.
    fn press(&mut self, entry: Entry, cx: &mut Context<Self>) {
        let window = self.window_of(entry);
        let Some(window) = window.filter(|w| cx.active_window() == Some(*w)) else {
            match entry {
                Entry::Feature(i) => self.open_feature(i, cx),
                Entry::Settings => self.open_own(Own::Settings, cx),
            }
            return;
        };
        let panel = cx.entity();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                panel.update(cx, |panel, cx| match entry {
                    Entry::Feature(i) => panel.close_feature(i, window, cx),
                    Entry::Settings => panel.close_settings(window, cx),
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

/// The dock's menu, beside the bar in a window over the rest of its screen,
/// see-through, for a press beside the menu to close it. It doesn't take the
/// keyboard. A popup of the dock's would, but while one is open Sway keeps
/// the keyboard on the client that had it, whichever is switched to.
struct Menu {
    menu: Entity<ContextMenu>,
    _left: Task<()>,
}

impl Menu {
    fn new(
        groups: Groups,
        at: Point<Pixels>,
        dock: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // No shadow around it to keep clear of.
        window.set_client_inset(Pixels::ZERO);
        let menu = cx.new(|cx| {
            let mut menu = ContextMenu::new(window, cx);
            menu.open(groups, at, None, window, cx);
            menu
        });
        cx.observe_in(&menu, window, |_, menu, window, cx| {
            if !menu.read(cx).is_open() {
                // After what was picked, which is still to come and needs it.
                window.defer(cx, |window, _| window.remove_window());
            }
        })
        .detach();
        // It isn't told of a press on another screen, or on the desktop's
        // bars: it closes once the pointer is there.
        let left = cx.spawn_in(window, async move |_, cx| {
            let mut away = false;
            loop {
                cx.background_executor().timer(LEFT).await;
                let here = cx.update(|window, _| window.is_window_hovered());
                let Ok(here) = here else { return };
                let on_dock = dock.update(cx, |_, window, _| window.is_window_hovered());
                let was = std::mem::replace(&mut away, !here && !matches!(on_dock, Ok(true)));
                // It doesn't outlive the dock, even one that went as it opened.
                if on_dock.is_err() || (was && away) {
                    let _ = cx.update(|window, _| window.remove_window());
                    return;
                }
            }
        });
        Menu { menu, _left: left }
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.menu.clone();
        div().size_full().font_family(font(cx)).child(menu)
    }
}

/// Close the dock's menu. Whether it was open. Not while the panel is
/// updated, as it's told of the window that closed.
fn close_menu(panel: &Entity<Panel>, cx: &mut App) -> bool {
    let menu = panel.update(cx, |panel, _| panel.dock.menu.take());
    menu.is_some_and(|menu| {
        let closed = menu.update(cx, |_, window, _| window.remove_window());
        closed.is_ok()
    })
}

/// The dock's view: the bar against its edge of the screen, and beside it
/// the room where the name of the icon under the pointer shows, which is
/// see-through and lets clicks by.
struct Bar {
    panel: Entity<Panel>,
    side: DockSide,
    /// Whether other windows make room for it.
    reserve: bool,
    /// Whether nothing of it is seen, on a workspace without EVE.
    hidden: bool,
    /// The icon under the pointer, or the last one that was: see `item`.
    over: Option<Entry>,
    held: Option<Held>,
    opening_menu: bool,
    _subs: Vec<gpui::Subscription>,
}

impl Bar {
    fn new(
        panel: Entity<Panel>,
        side: DockSide,
        reserve: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hidden = panel.read(cx).dock.hidden;
        let shared = &panel.read(cx).shared;
        let (happened, store) = (shared.happened.clone(), shared.store.clone());
        let eve = shared.eve.clone();
        let subs = vec![
            cx.observe_in(&panel, window, |bar, panel, window, cx| {
                bar.hide(panel.read(cx).dock.hidden, window);
                cx.notify();
            }),
            cx.observe(&happened, |_, _, cx| cx.notify()),
            cx.observe(&eve, |_, _, cx| cx.notify()),
            // What an Intel window shows, which its number goes by, and the
            // icons' order.
            cx.observe(&store, |_, _, cx| cx.notify()),
        ];
        Bar {
            panel,
            side,
            reserve,
            hidden,
            over: None,
            held: None,
            opening_menu: false,
            _subs: subs,
        }
    }

    /// Leave nothing of it to see, or show it again. Its window stays, for it
    /// to be there as soon as the workspace is: opening one takes a while.
    fn hide(&mut self, hidden: bool, window: &mut Window) {
        if hidden == self.hidden {
            return;
        }
        self.hidden = hidden;
        // What was being dragged goes back.
        (self.held, self.over) = (None, None);
        if self.reserve {
            window.set_exclusive_zone(if hidden { Pixels::ZERO } else { size::DOCK });
        }
    }

    /// Take the pointer on the bar, not on what's see-through, and nowhere
    /// while it's hidden. Said anew each time it's drawn: as it opens, the
    /// window can be as wide as the screen for a moment, already as high as
    /// it stays, and on the right the bar is somewhere else then.
    fn keep_to_bar(&self, window: &Window) -> impl IntoElement {
        layer::take_clicks((!self.hidden).then(|| self.bounds(window)))
    }

    /// Where the bar is in its window.
    fn bounds(&self, window: &Window) -> Bounds<Pixels> {
        bar_in(window.viewport_size(), self.side)
    }

    fn press(&mut self, entry: Entry, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| panel.press(entry, cx));
    }

    /// The left button went down on an icon.
    fn hold(&mut self, entry: Entry, at: Point<Pixels>, cx: &mut Context<Self>) {
        let panel = self.panel.read(cx);
        let locked = panel.shared.config(cx).dock.locked;
        let features = panel.ordered_features(cx);
        let from = (features.iter()).position(|f| Entry::Feature(f.id) == entry);
        let Some(from) = from.filter(|_| !locked) else {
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

    /// What a right click on the bar opens.
    fn menu(&self, cx: &App) -> Groups {
        let panel = self.panel.read(cx);
        let dock = &panel.shared.config(cx).dock;
        let shared = panel.shared.clone();
        let lock = MenuItem::check("Lock Dock", dock.locked, move |on, _, cx| {
            shared.edit(cx, move |c| c.dock.locked = on);
        });
        let side = |label, side| {
            let shared = panel.shared.clone();
            MenuItem::radio("Side", label, dock.side == side, move |window, cx| {
                // The dock goes there, so the menu isn't beside it any more.
                window.remove_window();
                shared.edit(cx, move |c| c.dock.side = side);
            })
        };
        let shared = panel.shared.clone();
        let reset = MenuItem::new("Reset Order", move |_, cx| {
            shared.edit(cx, |c| c.dock.order.clear());
        });
        let quitting = self.panel.clone();
        let quit = MenuItem::new("Quit", move |_, cx| quitting.update(cx, Panel::quit));
        let ends = vec![
            #[cfg(unix)]
            MenuItem::new("Stop EVE Clients", |_, _| crate::tray::stop_clients())
                .disabled(!crate::tray::clients_running()),
            quit,
        ];
        vec![
            vec![lock],
            vec![
                side("Dock on the Left", DockSide::Left),
                side("Dock on the Right", DockSide::Right),
            ],
            vec![reset.disabled(!panel.reordered(cx))],
            // As the tray's, which there may not be.
            ends,
        ]
    }

    fn open_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.opening_menu {
            return;
        }
        let panel = self.panel.read(cx);
        let Some(spot) = panel.dock.at.clone() else {
            return;
        };
        let Some(screen) = layer::display(&spot.screen, cx) else {
            return;
        };
        // Level with the bar, for the pointer to be at the same height in
        // both: a bar that reserves its room is placed before the desktop's
        // own on Sway, as high as the screen, and after them on Hyprland.
        let screens = layer::screens(cx).read(cx);
        let height = screens.height(&spot.screen);
        let over_bars =
            spot.reserve && height.is_some_and(|h| window.viewport_size().height >= h - size::LINE);
        // Beside the bar, whether or not that has its room to itself.
        let beside = if spot.reserve && !over_bars {
            Pixels::ZERO
        } else {
            size::DOCK
        };
        let mut margin = Edges::default();
        let x = if self.side == DockSide::Right {
            margin.right = beside;
            // As far as there's room.
            Pixels::MAX
        } else {
            margin.left = beside;
            Pixels::ZERO
        };
        let mut options = layer::options(
            "dopamisk-dock-menu",
            screen,
            Anchor::all(),
            gpui::Size::default(),
            margin,
        );
        if let (true, WindowKind::LayerShell(shell)) = (over_bars, &mut options.kind) {
            // -1 is over the room others reserve.
            shell.exclusive_zone = Some(-size::LINE);
        }
        self.opening_menu = true;
        let (groups, at) = (self.menu(cx), point(x, at.y));
        let dock = window.window_handle();
        let opened = cx.open_window(options, move |window, cx| {
            cx.new(|cx| Menu::new(groups, at, dock, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |bar, cx| {
                bar.opening_menu = false;
                bar.panel.update(cx, |panel, cx| match opened {
                    Ok(window) => {
                        panel.dock.menu = Some(window.into());
                        cx.notify();
                    }
                    Err(e) => eprintln!("Panel: couldn't open the dock's menu: {e}"),
                });
            });
        })
        .detach();
    }

    /// A press on the bar, before what's under the pointer hears of it.
    fn pressed(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if close_menu(&self.panel, cx) {
            // One beside the menu only closes it. The names show again.
            cx.stop_propagation();
            cx.notify();
        } else if ev.button == MouseButton::Right && self.held.is_none() {
            cx.stop_propagation();
            self.open_menu(ev.position, window, cx);
        }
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
        // The menu goes where the name is.
        let named = hovered && self.panel.read(cx).dock.menu.is_none();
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
            .when(named && self.over == Some(entry), |b| {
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

/// Where the bar is in a window of the size `view`.
fn bar_in(view: Size<Pixels>, side: DockSide) -> Bounds<Pixels> {
    let x = match side {
        DockSide::Right => view.width - size::DOCK,
        DockSide::Left | DockSide::Off => Pixels::ZERO,
    };
    Bounds {
        origin: point(x, Pixels::ZERO),
        size: gpui::size(size::DOCK, view.height),
    }
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let take_clicks = self.keep_to_bar(window);
        if self.hidden {
            return div().child(take_clicks);
        }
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
            .capture_any_mouse_down(cx.listener(Self::pressed))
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
            .child(take_clicks)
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

    /// What Hyprland was seen to do as the dock opens: the screen's width
    /// first, then its own, with the same height.
    #[test]
    fn the_bar_follows_the_width_alone() {
        let px = gpui::px;
        let bar = |width, side| {
            let bar = bar_in(gpui::size(px(width), px(2116.)), side);
            assert_eq!(bar.size, gpui::size(size::DOCK, px(2116.)));
            bar.left()
        };
        let widths = [3840., 288.];
        let right = widths.map(|width| bar(width, DockSide::Right));
        assert_eq!(right, [px(3840.) - size::DOCK, px(288.) - size::DOCK]);
        let left = widths.map(|width| bar(width, DockSide::Left));
        assert_eq!(left, [Pixels::ZERO; 2]);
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
