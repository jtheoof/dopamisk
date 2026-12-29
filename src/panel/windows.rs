//! Dopamisk's windows. Its own ones ([`Own`]): the Main Window and Settings.
//! And features in windows of their own, as EVE's:
//! each is a [`Screen`](super::screens::Screen) like the panel's, its
//! state alive as long as the app, in a window with Dopamisk's title bar.
//! They're listed in `screens::windows`.

use std::rc::Rc;

use gpui::{
    prelude::*, px, size, AnyView, AnyWindowHandle, App, Bounds, Context, Entity, Pixels,
    SharedString, Size, TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowId,
    WindowOptions,
};
use gpui_component::Root;

use super::about::About;
use super::app::{Mode, Panel};
use super::chrome::{self, Chrome, TitleIcon, WindowMenu};
use super::history::{Of, Walk};
use super::kit::{self, ContextMenu, Tabs};
use super::main_window::{self, MainWindow};
use super::order;
use super::screens::AnyScreen;
use super::theme;
use crate::preview_common::{MAIN_TITLE, WINDOW_TITLE_PREFIX};

/// The `dopamisk.desktop` basename, for the desktop's icon.
pub const APP_ID: &str = "dopamisk";

/// Which feature it is, whatever comes before it or goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FeatureId(pub usize);

/// A feature and its window, while it's open.
pub struct Feature {
    pub id: FeatureId,
    /// What the config knows it by.
    key: &'static str,
    pub screen: Rc<dyn AnyScreen>,
    at: At,
}

/// Where a window is, if it's anywhere.
#[derive(Clone, Copy, Default)]
struct At {
    window: Option<AnyWindowHandle>,
    opening: bool,
}

/// A window of Dopamisk's own, of which there's one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    /// The list of the features: see [`main_window`].
    Main,
    Settings,
    About,
}

impl Own {
    pub const ALL: [Own; 3] = [Own::Main, Own::Settings, Own::About];

    /// What the list of open windows knows it by. No feature has the same.
    pub fn key(self) -> &'static str {
        match self {
            Own::Main => "main",
            Own::Settings => "settings",
            Own::About => "about",
        }
    }

    /// Its title for the desktop: the previews tell by it that Dopamisk has
    /// the focus.
    fn title(self) -> String {
        match self {
            Own::Main => MAIN_TITLE.into(),
            Own::Settings => format!("{WINDOW_TITLE_PREFIX}Settings"),
            Own::About => format!("{WINDOW_TITLE_PREFIX}About"),
        }
    }
}

/// Dopamisk's own windows, while they're open.
#[derive(Default)]
pub struct Owned([At; Own::ALL.len()]);

impl Feature {
    pub fn new(id: FeatureId, key: &'static str, screen: Rc<dyn AnyScreen>) -> Self {
        Feature {
            id,
            key,
            screen,
            at: At::default(),
        }
    }

    pub fn window(&self) -> Option<AnyWindowHandle> {
        self.at.window
    }

    pub fn is_open(&self) -> bool {
        self.at.window.is_some()
    }
}

fn window_title(feature: &SharedString) -> String {
    format!("{WINDOW_TITLE_PREFIX}{feature}")
}

/// Focus `window`, and put it over the others. False if it's gone.
pub fn raise(window: AnyWindowHandle, title: String, cx: &mut App) -> bool {
    let there = window
        .update(cx, |_, window, _| window.activate_window())
        .is_ok();
    #[cfg(unix)]
    if there {
        cx.background_spawn(async move {
            if let Err(e) = crate::wayland_backends::raise_own_window(&title) {
                eprintln!("Panel: couldn't raise {title}: {e:#}");
            }
        })
        .detach();
    }
    there
}

impl Panel {
    pub fn feature(&self, id: FeatureId) -> Option<&Feature> {
        self.features.iter().find(|f| f.id == id)
    }

    fn feature_mut(&mut self, id: FeatureId) -> Option<&mut Feature> {
        self.features.iter_mut().find(|f| f.id == id)
    }

    pub fn open_windows(&self) -> Vec<AnyWindowHandle> {
        let features = self.features.iter().map(|f| &f.at);
        let all = self.owned.0.iter().chain(features);
        all.filter_map(|at| at.window).collect()
    }

    /// What a window opened now is to the desktop at first: something else if
    /// it was open when Dopamisk stopped.
    fn first_app_id(&self) -> &'static str {
        #[cfg(unix)]
        if self.reopen.under_way {
            let takes_over = matches!(self.mode, Mode::Restarted(Some(_)));
            return crate::window_places::first_app_id(takes_over);
        }
        APP_ID
    }

    pub fn feature_by_key(&self, key: &str) -> Option<FeatureId> {
        self.features.iter().find(|f| f.key == key).map(|f| f.id)
    }

    /// The title of the window with this key, for the desktop.
    pub fn title_of(&self, key: &str, cx: &App) -> Option<String> {
        if let Some(own) = Own::ALL.into_iter().find(|own| own.key() == key) {
            return Some(own.title());
        }
        let feature = self.features.iter().find(|f| f.key == key)?;
        Some(window_title(&feature.screen.title(cx)))
    }

    /// The keys of the windows that are open, or about to be.
    pub fn open_keys(&self) -> Vec<&'static str> {
        let own = Own::ALL
            .into_iter()
            .map(|o| (o.key(), &self.owned.0[o as usize]));
        let features = self.features.iter().map(|f| (f.key, &f.at));
        own.chain(features)
            .filter(|(_, at)| at.window.is_some() || at.opening)
            .map(|(key, _)| key)
            .collect()
    }

    fn feature_keys(&self) -> Vec<&'static str> {
        self.features.iter().map(|f| f.key).collect()
    }

    /// The features in the player's order: the dock's and the Main Window's.
    pub fn ordered_features(&self, cx: &App) -> Vec<&Feature> {
        let order = order::sorted(&self.shared.config(cx).dock.order, &self.feature_keys());
        let of = |key| self.features.iter().find(|f| f.key == key);
        order.into_iter().filter_map(of).collect()
    }

    /// Whether they aren't in the default order.
    pub fn reordered(&self, cx: &App) -> bool {
        let all = self.feature_keys();
        order::sorted(&self.shared.config(cx).dock.order, &all) != all
    }

    /// Move the feature at `from` in the player's order to `to`, and keep it
    /// so.
    pub fn move_feature(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let all = self.feature_keys();
        let order = order::sorted(&self.shared.config(cx).dock.order, &all);
        let new = order::moved(&order, from, to);
        if new == order {
            return;
        }
        let new = order::to_save(&new, &all);
        self.shared.edit(cx, move |c| c.dock.order = new.clone());
    }

    /// Move a feature one place down in the player's order, or up.
    pub fn step_feature(&mut self, id: FeatureId, down: bool, cx: &mut Context<Self>) {
        let at = (self.ordered_features(cx).iter()).position(|f| f.id == id);
        let Some(at) = at else { return };
        let to = if down { at + 1 } else { at.saturating_sub(1) };
        self.move_feature(at, to, cx);
    }

    /// Open a feature's window, or raise it if it's open.
    pub fn open_feature(&mut self, id: FeatureId, cx: &mut Context<Self>) {
        let panel = cx.entity();
        let shared = self.shared.clone();
        let Some(feature) = self.feature_mut(id) else {
            return;
        };
        if let Some(window) = feature.at.window {
            if raise(window, window_title(&feature.screen.title(cx)), cx) {
                return;
            }
            feature.at.window = None;
        }
        if feature.at.opening {
            return;
        }
        feature.at.opening = true;
        let screen = feature.screen.clone();
        let title = screen.title(cx);
        let (w, h) = (shared.config(cx).windows.get(&*title).copied())
            .unwrap_or_else(|| screen.default_size());
        let least = size(theme::size::FEATURE_MIN_W, theme::size::FEATURE_MIN_H);
        let app_id = self.first_app_id();
        let options = options(window_title(&title), (w, h), least, app_id, cx);
        let opened = cx.open_window(options, move |window, cx| {
            let frame = cx.new(|cx| Frame::new(panel, id, screen, window, cx));
            cx.new(|cx| Root::new(frame, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |panel, cx| {
                let Some(feature) = panel.feature_mut(id) else {
                    return;
                };
                feature.at.opening = false;
                match opened {
                    Ok(window) => {
                        feature.at.window = Some(window.into());
                        feature.screen.shown(true, cx);
                        panel.keep_open(cx);
                        cx.notify();
                    }
                    Err(e) => {
                        eprintln!("Panel: couldn't open {title}: {e}");
                        panel.quit_once_idle(cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Close a feature's window, unless it's writing. What's being typed
    /// is kept first.
    pub fn close_feature(&mut self, id: FeatureId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(job) = self.feature(id).and_then(|f| f.screen.busy(cx)) {
            eprintln!("Panel: not closing while busy ({job})");
            return;
        }
        kit::commit_typing(window, cx);
        window.defer(cx, |window, _| window.remove_window());
    }

    /// Whether the window closed was a feature's.
    pub fn feature_closed(&mut self, id: WindowId, cx: &mut Context<Self>) -> bool {
        let closed = |f: &&mut Feature| f.at.window.is_some_and(|w| w.window_id() == id);
        let Some(feature) = self.features.iter_mut().find(closed) else {
            return false;
        };
        feature.at.window = None;
        feature.screen.shown(false, cx);
        cx.notify();
        true
    }

    pub fn own_window(&self, own: Own) -> Option<AnyWindowHandle> {
        self.owned.0[own as usize].window
    }

    /// Open one of Dopamisk's own windows, or raise it if it's open.
    pub fn open_own(&mut self, own: Own, cx: &mut Context<Self>) {
        let at = &mut self.owned.0[own as usize];
        if let Some(window) = at.window {
            if raise(window, own.title(), cx) {
                return;
            }
            at.window = None;
        }
        if at.opening {
            return;
        }
        at.opening = true;
        let config = self.shared.config(cx);
        let (first, least) = match own {
            Own::Main => {
                let kept = config.windows.get(main_window::KEY).copied();
                let usual = (theme::size::MAIN_W, theme::size::MAIN_H);
                let before = theme::size::MAIN_H_BEFORE.map(|high| (theme::size::MAIN_W, high));
                let first = kept.filter(|kept| !before.contains(kept)).unwrap_or(usual);
                (first, (theme::size::MAIN_MIN_W, theme::size::FEATURE_MIN_H))
            }
            Own::Settings => (
                (config.window_width, config.window_height),
                (theme::size::WINDOW_MIN_W, theme::size::WINDOW_MIN_H),
            ),
            Own::About => (
                (theme::size::ABOUT_W, theme::size::ABOUT_H),
                (theme::size::FEATURE_MIN_W, theme::size::FEATURE_MIN_H),
            ),
        };
        // One kept from when it could be smaller.
        let whole = |p: Pixels| f32::from(p) as u32;
        let first = (first.0.max(whole(least.0)), first.1.max(whole(least.1)));
        let app_id = self.first_app_id();
        let options = options(own.title(), first, size(least.0, least.1), app_id, cx);
        let panel = cx.entity();
        let opened = cx.open_window(options, move |window, cx| {
            let view: AnyView = match own {
                Own::Main => cx.new(|cx| MainWindow::new(panel, window, cx)).into(),
                Own::Settings => cx.new(|cx| Chrome::new(panel, window, cx)).into(),
                Own::About => cx.new(|cx| About::new(panel, window, cx)).into(),
            };
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |panel, cx| {
                let at = &mut panel.owned.0[own as usize];
                at.opening = false;
                match opened {
                    Ok(window) => {
                        at.window = Some(window.into());
                        if own == Own::Settings {
                            panel.show_active(true, cx);
                        }
                        panel.keep_open(cx);
                        cx.notify();
                    }
                    Err(e) => {
                        eprintln!("Panel: couldn't open {}: {e}", own.title());
                        panel.quit_once_idle(cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Whether the window closed was one of Dopamisk's own.
    pub fn own_closed(&mut self, id: WindowId, cx: &mut Context<Self>) -> bool {
        let is = |own: &Own| self.own_window(*own).is_some_and(|w| w.window_id() == id);
        let Some(own) = Own::ALL.into_iter().find(is) else {
            return false;
        };
        self.owned.0[own as usize].window = None;
        if own == Own::Settings {
            self.show_active(false, cx);
        }
        cx.notify();
        true
    }

    /// Whether a window is open, or about to be. The dock isn't one, nor are
    /// the previews and notifications.
    pub fn has_window(&self) -> bool {
        let features = self.features.iter().map(|f| &f.at);
        let mut all = self.owned.0.iter().chain(features);
        all.any(|at| at.window.is_some() || at.opening)
    }
}

/// What all of these windows are opened with.
fn options(
    title: String,
    (w, h): (u32, u32),
    least: Size<Pixels>,
    app_id: &'static str,
    cx: &App,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(w as f32), px(h as f32)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        app_id: Some(app_id.into()),
        window_min_size: Some(least),
        // Our own title bar, everywhere: no second one from KWin, and
        // one at all on GNOME.
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    }
}

/// A feature's window: the title bar, and the feature in all the rest.
struct Frame {
    panel: Entity<Panel>,
    id: FeatureId,
    screen: Rc<dyn AnyScreen>,
    view: AnyView,
    walk: Entity<Walk>,
    menu: Entity<ContextMenu>,
    _subs: Vec<gpui::Subscription>,
}

impl Frame {
    fn new(
        panel: Entity<Panel>,
        id: FeatureId,
        screen: Rc<dyn AnyScreen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = panel.read(cx).shared.clone();
        let walk = Walk::new(&panel, Of::Feature(screen.clone()), window, cx);
        let view = screen.view(&shared, window, cx);
        let weak = panel.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            // `close_feature` does it.
            weak.update(cx, |p, cx| p.close_feature(id, window, cx))
                .is_err()
        });
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let frame = cx.weak_entity();
        let changed = move |cx: &mut App| {
            let _ = frame.update(cx, |_, cx| cx.notify());
        };
        let changes = screen.observe(Box::new(changed), cx);
        let subs = vec![
            // Its menu may have other items, or none.
            changes,
            // The `⋮` is lit while it's open.
            cx.observe(&menu, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |frame, _, cx| {
                cx.notify();
                // The dock shows which window has the focus.
                frame.panel.update(cx, |_, cx| cx.notify());
            }),
            cx.observe_window_bounds(window, move |frame, window, cx| {
                chrome::keep_size(frame.screen.title(cx), &shared, window, cx)
            }),
        ];
        Frame {
            panel,
            id,
            screen,
            view,
            walk,
            menu,
            _subs: subs,
        }
    }
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = self.screen.clone();
        let (title, icon) = (screen.title(cx), TitleIcon::Glyph(Box::new(screen.icon())));
        let (panel, id) = (self.panel.downgrade(), self.id);
        let close = move |window: &mut Window, cx: &mut gpui::App| {
            let closed = panel.update(cx, |p, cx| p.close_feature(id, window, cx));
            if closed.is_err() {
                window.remove_window();
            }
        };
        let has_menu = !screen.menu(cx).is_empty();
        if !has_menu && self.menu.read(cx).is_open() {
            // Its tab was left meanwhile.
            let menu = self.menu.clone();
            window.defer(cx, move |window, cx| {
                menu.update(cx, |m, cx| m.close(window, cx))
            });
        }
        let menu = has_menu.then(|| WindowMenu {
            menu: self.menu.clone(),
            items: Box::new(move |cx| screen.menu(cx)),
        });
        let tabs = self.screen.tabs(cx).map(|(tabs, selected)| {
            let screen = self.screen.clone();
            Tabs::new("window", tabs)
                .in_header()
                .selected(selected)
                .on_select(move |tab, _, cx| screen.pick_tab(tab, cx))
                .into_any_element()
        });
        // The first of them says what the window is.
        let title = if tabs.is_some() { "".into() } else { title };
        let bar = chrome::title_bar(title, icon, tabs, menu, close, window, cx);
        chrome::window_frame(window, cx)
            .child(bar)
            .child(self.walk.clone())
            .child(gpui::div().flex_1().min_h_0().child(self.view.clone()))
            .children(chrome::resize_handles(window))
            .child(self.menu.clone())
    }
}
