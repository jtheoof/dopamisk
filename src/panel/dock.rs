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
//! The Feed's icon is apart, at the bottom, and opens its list beside the
//! bar rather than its window. The list is in the dock's own window: one
//! opened later would lie over the notifications, on Hyprland at least.
//!
//! [`Panel::sync_dock`] opens, moves or closes it to match the config and
//! the screens connected, and is called whenever either changes.

use std::time::Duration;

use gpui::layer_shell::Anchor;
use gpui::{
    div, point, prelude::*, AnyWindowHandle, App, Bounds, ClickEvent, Context, Edges, Entity,
    MouseButton, MouseDownEvent, Pixels, SharedString, Window, WindowId, WindowKind,
};
use gpui_component::Icon;

use super::app::{Mode, Panel};
use super::chrome::{over_corner, say_news};
use super::kit::{icons, tooltip_beside};
use super::layer;
use super::screens::feed::list::{self, FeedList, Place};
use super::screens::intel_window::IntelWindow;
use super::screens::Screen as _;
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
    /// The Feed's list, beside the bar.
    Feed,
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
            // The tooltips and the Feed's list have theirs beside it.
            gpui::size(size::DOCK + size::DOCK_BESIDE, Pixels::ZERO),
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

    fn window_of(&self, entry: Entry) -> Option<AnyWindowHandle> {
        match entry {
            Entry::Feature(i) => self.feature(i).and_then(|f| f.window()),
            Entry::Settings => self.window,
            Entry::Feed => None,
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
                // The bar's own.
                Entry::Feed => {}
            }
            return;
        };
        let panel = cx.entity();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                panel.update(cx, |panel, cx| match entry {
                    Entry::Feature(i) => panel.close_feature(i, window, cx),
                    Entry::Settings => panel.close(window, cx),
                    Entry::Feed => {}
                })
            });
        });
    }
}

/// The dock's view: the bar against its edge of the screen, and beside it
/// the room where the name of the icon under the pointer shows, which is
/// see-through and lets clicks by, and the Feed's list while it's open.
struct Bar {
    panel: Entity<Panel>,
    side: DockSide,
    /// The icon under the pointer, or the last one that was: see `item`.
    over: Option<Entry>,
    /// The Feed's list, while it's open.
    list: Option<(Entity<FeedList>, gpui::Subscription)>,
    /// What its input region was set for: the window's height, and whether
    /// the list is open.
    region: (Pixels, bool),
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
            // What an Intel window shows, which its number goes by.
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe_window_bounds(window, |bar, window, _| bar.keep_to_bar(window)),
        ];
        let mut bar = Bar {
            panel,
            side,
            over: None,
            list: None,
            region: (Pixels::ZERO, false),
            _subs: subs,
        };
        bar.keep_to_bar(window);
        bar
    }

    /// Take the pointer on the bar and the list, not on what's see-through.
    fn keep_to_bar(&mut self, window: &mut Window) {
        let view = window.viewport_size();
        let region = (view.height, self.list.is_some());
        if region == self.region {
            return;
        }
        self.region = region;
        let x = match self.side {
            DockSide::Right => view.width - size::DOCK,
            DockSide::Left | DockSide::Off => Pixels::ZERO,
        };
        let bar = Bounds {
            origin: point(x, Pixels::ZERO),
            size: gpui::size(size::DOCK, view.height),
        };
        let list = self.list.is_some().then(|| self.list_bounds(window));
        let region: Vec<_> = [bar].into_iter().chain(list).collect();
        window.set_input_region(Some(&region));
    }

    /// Where the list goes: beside the bar, from its icon up.
    fn list_bounds(&self, window: &Window) -> Bounds<Pixels> {
        let view = window.viewport_size();
        let height = size::FEED_DOCK_H.min(view.height - size::S4 * 2.);
        let x = match self.side {
            DockSide::Right => view.width - size::DOCK - size::S4 - size::FEED_DOCK,
            DockSide::Left | DockSide::Off => size::DOCK + size::S4,
        };
        Bounds {
            origin: point(x, view.height - size::S4 - height),
            size: gpui::size(size::FEED_DOCK, height),
        }
    }

    fn press(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        if entry != Entry::Feed {
            self.panel.update(cx, |panel, cx| panel.press(entry, cx));
            return;
        }
        self.list = match self.list.take() {
            Some(_) => None,
            None => {
                let shared = self.panel.read(cx).shared.clone();
                let list = cx.new(|cx| FeedList::new(&shared, Place::Dock, window, cx));
                let sub = cx.subscribe_in(&list, window, Self::listed);
                Some((list, sub))
            }
        };
        self.keep_to_bar(window);
        cx.notify();
    }

    /// What the list asks for.
    fn listed(
        &mut self,
        _: &Entity<FeedList>,
        ev: &list::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            list::Event::Window => self.panel.update(cx, |panel, cx| {
                let feed =
                    (panel.features.iter()).find(|f| f.screen.title(cx) == IntelWindow::TITLE);
                if let Some(id) = feed.map(|f| f.id) {
                    panel.open_feature(id, cx);
                }
            }),
            list::Event::Close => {}
            // Its entries open in place.
            list::Event::Pick(_) => return,
        }
        self.list = None;
        self.keep_to_bar(window);
        cx.notify();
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
        let listing = entry == Entry::Feed && self.list.is_some();
        let open = of.is_some() || listing;
        let front = of.is_some() && cx.active_window() == of;
        let right = self.side == DockSide::Right;
        // Once the pointer has left the dock, gpui still goes by where it
        // last was, and says that icon is under it.
        let hovered = window.is_window_hovered();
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
            .text_color(color(if front { t.text_strong } else { t.text }))
            .when(front, |b| b.bg(color(t.selected)))
            .when(hovered && !front, |b| b.hover(|s| s.bg(color(t.hover))))
            .when(open, |b| {
                let bar = div().absolute().top_0().bottom_0().w(size::LINE);
                let bar = if right { bar.right_0() } else { bar.left_0() };
                b.child(bar.bg(color(t.selected_bar)))
            })
            .child(over_corner(icon.size(size::NAV_ICON), news, &t))
            // Not over the list that says so itself.
            .when(hovered && !listing && self.over == Some(entry), |b| {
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
            // On press, as the sidebar. The release is dropped: it would
            // close the window just raised. Other clicks are a screen
            // reader's.
            .capture_any_mouse_down(cx.listener(move |bar, ev: &MouseDownEvent, window, cx| {
                if ev.button == MouseButton::Left {
                    bar.press(entry, window, cx);
                }
            }))
            .on_click(cx.listener(move |bar, ev: &ClickEvent, window, cx| {
                if !matches!(ev, ClickEvent::Mouse(_)) {
                    bar.press(entry, window, cx);
                }
            }))
    }
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let right = self.side == DockSide::Right;
        let item = |id, title: SharedString, icon, news| {
            let entry = match title == IntelWindow::TITLE {
                true => Entry::Feed,
                false => Entry::Feature(id),
            };
            Item {
                entry,
                title,
                icon,
                news,
            }
        };
        let features = self.panel.read(cx).features.iter();
        let features = features.map(|f| (f.id, &f.screen));
        let (feed, features): (Vec<Item>, Vec<Item>) = features
            .map(|(id, s)| item(id, s.title(cx), s.icon(), s.news(cx)))
            .partition(|item| item.entry == Entry::Feed);
        let line = div().flex_none().h(size::LINE).bg(color(t.divider));
        let mut bar = div()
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
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for feature in features {
            bar = bar.child(self.item(feature, window, cx));
        }
        let settings = Item {
            entry: Entry::Settings,
            title: "Settings".into(),
            icon: Icon::new(icons::GEAR),
            news: News::default(),
        };
        bar = bar
            .child(line)
            .child(self.item(settings, window, cx))
            .child(div().flex_1());
        for feed in feed {
            bar = bar.child(self.item(feed, window, cx));
        }
        // Under the tooltips, so before the bar.
        let list = self.list.as_ref().map(|(list, _)| {
            let at = self.list_bounds(window);
            div()
                .absolute()
                .left(at.origin.x)
                .top(at.origin.y)
                .w(at.size.width)
                .h(at.size.height)
                .flex()
                .flex_col()
                .bg(color(t.surface_popup))
                .border_1()
                .border_color(color(t.border_popup))
                .child(list.clone())
        });
        div()
            .relative()
            .size_full()
            .flex()
            .when(right, |d| d.justify_end())
            .font_family(font(cx))
            .children(list)
            .child(bar)
            // Once the pointer has left the dock, gpui still goes by where it
            // last was: what's there would look hovered.
            .when(!window.is_window_hovered(), |d| {
                d.child(div().absolute().inset_0().occlude())
            })
    }
}
