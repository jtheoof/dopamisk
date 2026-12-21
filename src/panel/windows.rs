//! Features in windows of their own, as EVE's, opened from the sidebar:
//! each is a [`Screen`](super::screens::Screen) like the panel's, its
//! state alive as long as the app, in a window with Dopamisk's title bar.
//! They're listed in `screens::windows`.

use gpui::{
    prelude::*, px, size, AnyView, AnyWindowHandle, App, Bounds, Context, Entity, TitlebarOptions,
    Window, WindowBounds, WindowDecorations, WindowId, WindowOptions,
};
use gpui_component::Root;

use super::app::Panel;
use super::chrome::{self, TitleIcon, WindowMenu};
use super::history::{Of, Walk};
use super::kit::{self, ContextMenu};
use super::screens::AnyScreen;
use super::theme;
use crate::preview_common::WINDOW_TITLE_PREFIX;

/// A feature and its window, while it's open.
pub struct Feature {
    pub screen: Box<dyn AnyScreen>,
    window: Option<AnyWindowHandle>,
    opening: bool,
}

impl Feature {
    pub fn new(screen: Box<dyn AnyScreen>) -> Self {
        Feature {
            screen,
            window: None,
            opening: false,
        }
    }

    pub fn window(&self) -> Option<AnyWindowHandle> {
        self.window
    }

    pub fn is_open(&self) -> bool {
        self.window.is_some()
    }
}

fn window_title(feature: &str) -> String {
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
    /// Open a feature's window, or raise it if it's open.
    pub fn open_feature(&mut self, index: usize, cx: &mut Context<Self>) {
        let panel = cx.entity();
        let shared = self.shared.clone();
        let Some(feature) = self.features.get_mut(index) else {
            return;
        };
        if let Some(window) = feature.window {
            if raise(window, window_title(feature.screen.title()), cx) {
                return;
            }
            feature.window = None;
        }
        if feature.opening {
            return;
        }
        feature.opening = true;
        let title = feature.screen.title();
        let (w, h) = (shared.config(cx).windows.get(title).copied())
            .unwrap_or_else(|| feature.screen.default_size());
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(w as f32), px(h as f32)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(window_title(title).into()),
                ..Default::default()
            }),
            app_id: Some("dopamisk".into()),
            window_min_size: Some(size(theme::size::FEATURE_MIN_W, theme::size::FEATURE_MIN_H)),
            window_decorations: Some(WindowDecorations::Client),
            ..Default::default()
        };
        let opened = cx.open_window(options, move |window, cx| {
            let frame = cx.new(|cx| Frame::new(panel, index, window, cx));
            cx.new(|cx| Root::new(frame, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |panel, cx| {
                let feature = &mut panel.features[index];
                feature.opening = false;
                match opened {
                    Ok(window) => {
                        feature.window = Some(window.into());
                        feature.screen.shown(true, cx);
                        cx.notify();
                    }
                    Err(e) => {
                        eprintln!("Panel: couldn't open {title}: {e}");
                        panel.feature_failed(cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Close a feature's window, unless it's writing. What's being typed
    /// is kept first.
    pub fn close_feature(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(job) = self.features[index].screen.busy(cx) {
            eprintln!("Panel: not closing while busy ({job})");
            return;
        }
        kit::commit_typing(window, cx);
        window.defer(cx, |window, _| window.remove_window());
    }

    /// Whether the window closed was a feature's.
    pub fn feature_closed(&mut self, id: WindowId, cx: &mut Context<Self>) -> bool {
        let closed = |f: &&mut Feature| f.window.is_some_and(|w| w.window_id() == id);
        let Some(feature) = self.features.iter_mut().find(closed) else {
            return false;
        };
        feature.window = None;
        feature.screen.shown(false, cx);
        cx.notify();
        true
    }
}

/// A feature's window: the title bar, and the feature in all the rest.
struct Frame {
    panel: Entity<Panel>,
    index: usize,
    view: AnyView,
    walk: Entity<Walk>,
    menu: Entity<ContextMenu>,
    _subs: Vec<gpui::Subscription>,
}

impl Frame {
    fn new(
        panel: Entity<Panel>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = panel.read(cx).shared.clone();
        let walk = Walk::new(&panel, Of::Feature(index), window, cx);
        let view = panel.update(cx, |p, cx| {
            p.features[index].screen.view(&shared, window, cx)
        });
        let title = panel.read(cx).features[index].screen.title();
        let weak = panel.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            // `close_feature` does it.
            weak.update(cx, |p, cx| p.close_feature(index, window, cx))
                .is_err()
        });
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let frame = cx.weak_entity();
        let changed = move |cx: &mut App| {
            let _ = frame.update(cx, |_, cx| cx.notify());
        };
        let screen = panel.update(cx, |p, cx| {
            p.features[index].screen.observe(Box::new(changed), cx)
        });
        let subs = vec![
            // Its menu may have other items, or none.
            screen,
            // The `⋮` is lit while it's open.
            cx.observe(&menu, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |frame, _, cx| {
                cx.notify();
                // The dock shows which window has the focus.
                frame.panel.update(cx, |_, cx| cx.notify());
            }),
            cx.observe_window_bounds(window, move |_, window, cx| {
                let Some(size) = chrome::floating_size(window) else {
                    return;
                };
                if shared.config(cx).windows.get(title) != Some(&size) {
                    shared.edit(cx, move |c| {
                        c.windows.insert(title.into(), size);
                    });
                }
            }),
        ];
        Frame {
            panel,
            index,
            view,
            walk,
            menu,
            _subs: subs,
        }
    }
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = &self.panel.read(cx).features[self.index].screen;
        let (title, icon) = (screen.title(), TitleIcon::Glyph(Box::new(screen.icon())));
        let (panel, index) = (self.panel.downgrade(), self.index);
        let close = move |window: &mut Window, cx: &mut gpui::App| {
            let closed = panel.update(cx, |p, cx| p.close_feature(index, window, cx));
            if closed.is_err() {
                window.remove_window();
            }
        };
        let (panel, has_menu) = (self.panel.clone(), !screen.menu(cx).is_empty());
        if !has_menu && self.menu.read(cx).is_open() {
            // Its tab was left meanwhile.
            let menu = self.menu.clone();
            window.defer(cx, move |window, cx| {
                menu.update(cx, |m, cx| m.close(window, cx))
            });
        }
        let menu = has_menu.then(|| WindowMenu {
            menu: self.menu.clone(),
            items: Box::new(move |cx| panel.read(cx).features[index].screen.menu(cx)),
        });
        let bar = chrome::title_bar(title, icon, menu, close, window, cx);
        chrome::window_frame(window, cx)
            .child(bar)
            .child(self.walk.clone())
            .child(gpui::div().flex_1().min_h_0().child(self.view.clone()))
            .children(chrome::resize_handles(window))
            .child(self.menu.clone())
    }
}
