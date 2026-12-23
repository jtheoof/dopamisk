//! The panel as an app: the window (opened, closed to the tray, opened
//! again), the tray icon, requests from the tray and the daemon, the
//! config store's timers, and the screens' states, which outlive the
//! window.

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui::{
    prelude::*, px, size, AnyWindowHandle, App, Bounds, Context, Entity, Global, QuitMode,
    TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowId, WindowOptions,
};
use gpui_base::{set_reduce_motion_preference, ReduceMotionPreference};
use gpui_component::Root;

use super::chrome::Chrome;
use super::dock::Dock;
use super::eve_notifications::EveNotifications;
use super::happened::Happened;
use super::intel::Intel;
use super::intel_sources::IntelSources;
use super::logins::Logins;
use super::mining::Mining;
use super::pilots::Known;
use super::screens::{self, AnyScreen, Regions, Shared, Status};
use super::standings::Standings;
use super::store::Store;
use super::waypoints::Waypoints;
use super::windows::{raise, Feature, FeatureId};
use super::{kit, layer, theme};
use crate::config::{Config, LiveSettings};
use crate::panel_bridge::{self, UiRequest};
use crate::preview_common::PANEL_TITLE;
use crate::ui_font;

/// How often the store looks for edits to write.
const TICK: Duration = Duration::from_millis(100);
/// Every this many ticks: config.toml changed by someone else? the
/// previews hotkey? the version check?
const SLOW: u32 = 10;

/// How the panel runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `dopamisk start`: with the daemon, the tray icon and its settings.
    WithDaemon,
    /// `dopamisk panel`: the window alone, for development. No tray
    /// (it would show on the desktop's real tray), and closing quits.
    Alone,
    /// `dopamisk map` when no Dopamisk runs: only the feature's window
    /// this request opens. Closing it quits.
    Window(UiRequest),
}

/// Run the panel on this (the main) thread until it quits.
pub fn run(config: Config, live: Arc<Mutex<LiveSettings>>, mode: Mode) -> anyhow::Result<()> {
    panel_bridge::install();
    let font = ui_font::load_or_log("Panel");
    gpui_platform::application()
        .with_assets(kit::assets::Assets)
        // Closing the window doesn't quit: with the tray up Dopamisk
        // keeps running behind it. `Panel` quits when it should.
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            // No animations, whatever the desktop prefers: a dropdown's
            // list would fade in over 150 ms. `kit::Spinner` still turns.
            set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx);
            let family = ui_font::register(font, "Panel", cx);
            let store = cx.new(|_| Store::open(config));
            theme::init(family, &store, cx);
            layer::init(cx);
            let app = cx.new(|cx| Panel::new(store, live, mode, cx));
            cx.set_global(PanelGlobal(app.clone()));
            app.update(cx, |app, cx| app.start(cx));
        });
    Ok(())
}

/// Keeps the panel alive for as long as the app runs.
struct PanelGlobal(Entity<Panel>);

impl Global for PanelGlobal {}

/// Open the panel at a screen, by its title: for a feature's window to
/// lead to its settings.
pub fn show_screen(title: &'static str, cx: &mut App) {
    let Some(panel) = cx.try_global::<PanelGlobal>().map(|g| g.0.clone()) else {
        return;
    };
    // The screen asking may be the panel's: not while it's updated.
    cx.defer(move |cx| {
        panel.update(cx, |panel, cx| {
            if let Some(i) = panel.screens.iter().position(|s| s.title(cx) == title) {
                panel.select(i, cx);
            }
            panel.open_window(cx);
        });
    });
}

pub struct Panel {
    pub shared: Shared,
    pub screens: Vec<Rc<dyn AnyScreen>>,
    /// The screen shown, an index in `screens`.
    pub active: usize,
    /// The features with windows of their own, in the default order: see
    /// `ordered_features`.
    pub features: Vec<Feature>,
    pub window: Option<AnyWindowHandle>,
    opening: bool,
    /// The sidebar as a bar along a screen's edge, if it's wanted.
    pub dock: Dock,
    tray: Option<crate::tray::Tray>,
    /// Whether the tray icon was wanted when last looked at.
    tray_wanted: bool,
    pub mode: Mode,
    /// `show_previews` in the live settings at the last tick, to tell
    /// the toggle-previews hotkey (live changed) from a hand edit of
    /// config.toml (the config changed).
    last_live: bool,
    _subs: Vec<gpui::Subscription>,
}

impl Panel {
    fn new(
        store: Entity<Store>,
        live: Arc<Mutex<LiveSettings>>,
        mode: Mode,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(target_os = "linux")]
        let restack_supported = crate::window_manager::restack_supported(
            crate::window_manager::detect_display_server(),
            crate::window_manager::detect_wayland_compositor(),
        );
        #[cfg(not(target_os = "linux"))]
        let restack_supported = true;
        let status = cx.new(|_| Status {
            tray_error: None,
            restack_supported,
            with_daemon: mode == Mode::WithDaemon,
            one_window: matches!(mode, Mode::Window(_)),
            update: None,
        });
        let last_live = live.lock().map(|l| l.show_previews).unwrap_or(true);
        let intel = Intel::start(&store, cx);
        let mining = Mining::start(&store, &intel, matches!(mode, Mode::Window(_)), cx);
        let logins = Logins::new(cx);
        let standings = Standings::start(&store, &intel, &logins, cx);
        let alone = matches!(mode, Mode::Window(_));
        // Watched systems are on the map: another window has no use for them.
        let elsewhere = alone && !matches!(mode, Mode::Window(UiRequest::ShowOnMap(_)));
        let eve = EveNotifications::start(&store, &logins, !alone, cx);
        let sources = IntelSources::start(&store, &standings, &intel, !elsewhere, cx);
        let shared = Shared {
            store: store.clone(),
            live,
            status,
            happened: Happened::start(&store, &intel, &mining, &sources, &standings, &eve, cx),
            eve,
            sources,
            standings,
            mining,
            intel,
            logins,
            waypoints: Waypoints::new(cx),
            pilots: cx.new(|_| Known::default()),
            regions: cx.new(|_| Regions::new(&store)),
        };
        let screens = screens::all(&shared, cx);
        let features = screens::windows(&shared, cx);
        let last = shared.config(cx).screen.as_ref();
        let last = screens
            .iter()
            .position(|s| last.is_some_and(|l| *l == *s.title(cx)));
        let subs = vec![
            // "Keep running in the tray" may be switched on or off.
            // And the dock moved, or its screen unplugged.
            cx.observe(&store, |panel, _, cx| {
                panel.sync_tray(cx);
                panel.sync_dock(cx);
            }),
            cx.observe(&layer::screens(cx), |panel, _, cx| panel.sync_dock(cx)),
            cx.on_window_closed(|cx, id| {
                if let Some(panel) = cx.try_global::<PanelGlobal>().map(|g| g.0.clone()) {
                    panel.update(cx, |panel, cx| panel.window_closed(id, cx));
                }
            }),
        ];
        Panel {
            shared,
            screens,
            active: last.unwrap_or(0),
            features: (features.into_iter().enumerate())
                .map(|(i, (key, screen))| Feature::new(FeatureId(i), key, screen))
                .collect(),
            window: None,
            opening: false,
            dock: Dock::default(),
            tray: None,
            tray_wanted: false,
            mode,
            last_live,
            _subs: subs,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if let Mode::Window(request) = self.mode {
            self.listen(cx);
            self.tick(cx);
            self.request(request, cx);
            return;
        }
        self.sync_tray(cx);
        // Start hidden only if the tray came up, so there's always a way
        // back to the window.
        let hidden = self.tray.is_some() && self.shared.config(cx).start_in_tray;
        if !hidden {
            self.open_window(cx);
        }
        self.listen(cx);
        self.tick(cx);
    }

    /// Requests from the tray menu and the daemon (`show`).
    fn listen(&mut self, cx: &mut Context<Self>) {
        let mut requests = panel_bridge::requests();
        cx.spawn(async move |this, cx| {
            while let Some(request) = requests.next().await {
                if this
                    .update(cx, |panel, cx| panel.request(request, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn request(&mut self, request: UiRequest, cx: &mut Context<Self>) {
        match request {
            UiRequest::Open => self.open_window(cx),
            UiRequest::OpenFeature(title) => {
                let is = |f: &Feature| f.screen.title(cx) == title && !f.is_open();
                if let Some(id) = self.features.iter().find(|f| is(f)).map(|f| f.id) {
                    self.open_feature(id, cx);
                }
            }
            UiRequest::TogglePreviews => {
                // The live flag: the hotkey may have flipped it already.
                let mut show = true;
                self.shared.live(|l| {
                    l.show_previews = !l.show_previews;
                    show = l.show_previews;
                });
                crate::tray::refresh();
                self.last_live = show;
                self.shared.edit(cx, move |c| c.show_previews = show);
            }
            UiRequest::Quit => self.quit(cx),
            other => {
                for screen in self.all_screens() {
                    screen.request(&other, cx);
                }
                let opens = |f: &Feature| f.screen.opens_for(&other);
                if let Some(id) = self.features.iter().find(|f| opens(f)).map(|f| f.id) {
                    self.open_feature(id, cx);
                } else if let Some(index) = self.screens.iter().position(|s| s.opens_for(&other)) {
                    self.select(index, cx);
                    self.open_window(cx);
                }
            }
        }
    }

    /// Write edits once they stop; now and then, take in changes made by
    /// others.
    fn tick(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut n = 0u32;
            loop {
                cx.background_executor().timer(TICK).await;
                n = n.wrapping_add(1);
                if this
                    .update(cx, |panel, cx| panel.on_tick(n.is_multiple_of(SLOW), cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn on_tick(&mut self, slow: bool, cx: &mut Context<Self>) {
        let store = self.shared.store.clone();
        if let Some(save) = store.update(cx, |s, _| s.save_if_due(Instant::now())) {
            // Writing waits for the disk: not on the UI thread.
            let store = store.clone();
            cx.spawn(async move |_, cx| {
                let job = save.clone();
                cx.background_spawn(async move { job.run() }).await;
                store.update(cx, |s, cx| {
                    // It merges what's on disk: the config may have changed.
                    let _ = s.finish_save(&save);
                    cx.notify();
                });
            })
            .detach();
        }
        if !slow {
            return;
        }
        store.update(cx, |s, cx| {
            if s.reload_if_changed() {
                cx.notify();
            }
        });
        self.sync_show_previews(cx);
        let update = crate::version_check::get_update_status();
        let status = self.shared.status.clone();
        status.update(cx, |status, cx| {
            if format!("{:?}", status.update) != format!("{update:?}") {
                status.update = update;
                cx.notify();
            }
        });
    }

    /// Keep `show_previews` the same in the live settings and the config.
    /// The toggle-previews hotkey flips the live flag: save it, as if the
    /// checkbox had been clicked. Otherwise the config wins (a hand edit
    /// of config.toml): show it.
    fn sync_show_previews(&mut self, cx: &mut Context<Self>) {
        let Ok(live) = self.shared.live.lock().map(|l| l.show_previews) else {
            return;
        };
        let config = self.shared.config(cx).show_previews;
        if live != self.last_live {
            self.last_live = live;
            if live != config {
                self.shared.edit(cx, move |c| c.show_previews = live);
            }
        } else if config != live {
            self.shared.live(|l| l.show_previews = config);
            self.last_live = config;
            crate::tray::refresh();
        }
    }

    /// Show or remove the tray icon to match "keep running in the tray".
    fn sync_tray(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::WithDaemon {
            return;
        }
        let want = self.shared.config(cx).close_to_tray;
        if want == self.tray_wanted {
            // Where there's no tray, don't ask again at every edit: it
            // waits for an answer over D-Bus.
            return;
        }
        self.tray_wanted = want;
        let error = if !want {
            self.tray = None;
            None
        } else if self.tray.is_none() {
            let restack = self.shared.status.read(cx).restack_supported;
            match crate::tray::spawn(Arc::clone(&self.shared.live), restack) {
                Ok(tray) => {
                    self.tray = Some(tray);
                    None
                }
                Err(e) => {
                    eprintln!("tray icon unavailable: {e}");
                    Some(e)
                }
            }
        } else {
            None
        };
        self.shared.status.update(cx, |s, cx| {
            if s.tray_error != error {
                s.tray_error = error;
                cx.notify();
            }
        });
    }

    /// Open the window, or raise it if it's open.
    pub fn open_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.window {
            if raise(handle, PANEL_TITLE.into(), cx) {
                return;
            }
            self.window = None;
        }
        if self.opening {
            return;
        }
        self.opening = true;
        let config = self.shared.config(cx);
        let (w, h) = (config.window_width as f32, config.window_height as f32);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(w), px(h)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                // The previews tell the panel's focus by this title.
                title: Some(PANEL_TITLE.into()),
                ..Default::default()
            }),
            // The `dopamisk.desktop` basename, for the desktop's icon.
            app_id: Some("dopamisk".into()),
            window_min_size: Some(size(theme::size::WINDOW_MIN_W, theme::size::WINDOW_MIN_H)),
            // Our own title bar, everywhere: no second one from KWin, and
            // one at all on GNOME.
            window_decorations: Some(WindowDecorations::Client),
            ..Default::default()
        };
        let panel = cx.entity();
        let opened = cx.open_window(options, move |window, cx| {
            let chrome = cx.new(|cx| Chrome::new(panel, window, cx));
            cx.new(|cx| Root::new(chrome, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |panel, cx| {
                panel.opening = false;
                match opened {
                    Ok(handle) => {
                        panel.window = Some(handle.into());
                        panel.show_active(true, cx);
                        cx.notify();
                    }
                    Err(e) => {
                        eprintln!("Panel: couldn't open the window: {e}");
                        if panel.tray.is_none() && !panel.has_dock(cx) {
                            cx.quit();
                        }
                    }
                }
            });
        })
        .detach();
    }

    /// Show another screen.
    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index == self.active || index >= self.screens.len() {
            return;
        }
        self.show_active(false, cx);
        self.active = index;
        self.show_active(true, cx);
        cx.notify();
    }

    /// The same, by hand: it's there again the next time.
    pub fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        self.select(index, cx);
        let title = self.screens[self.active].title(cx);
        if self.shared.config(cx).screen.as_deref() != Some(&*title) {
            (self.shared).edit(cx, move |c| c.screen = Some(title.to_string()));
        }
    }

    fn show_active(&self, visible: bool, cx: &mut App) {
        self.screens[self.active].shown(visible, cx);
    }

    /// What a screen is writing, if any.
    pub fn busy(&self, cx: &App) -> Option<&'static str> {
        self.all_screens().find_map(|s| s.busy(cx))
    }

    /// The panel's and the features'.
    fn all_screens(&self) -> impl Iterator<Item = &dyn AnyScreen> {
        let features = self.features.iter().map(|f| f.screen.as_ref());
        self.screens.iter().map(|s| s.as_ref()).chain(features)
    }

    /// Close the window, its own button or the desktop's: refused while a
    /// screen writes (closing mid-Apply would leave the settings half
    /// written). Saves first, what's being typed included.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(job) = self.busy(cx) {
            eprintln!("Panel: not closing while busy ({job})");
            return;
        }
        kit::commit_typing(window, cx);
        let panel = cx.entity();
        window.defer(cx, move |window, cx| {
            panel.update(cx, |panel, cx| panel.flush(cx));
            window.remove_window();
        });
    }

    fn window_closed(&mut self, id: WindowId, cx: &mut Context<Self>) {
        if self.dock_closed(id, cx) {
            return;
        }
        if self.feature_closed(id, cx) {
            let alone = matches!(self.mode, Mode::Window(_));
            if alone && self.window.is_none() && !self.features.iter().any(Feature::is_open) {
                self.flush(cx);
                cx.quit();
            }
            return;
        }
        if self.window.map(|w| w.window_id()) != Some(id) {
            return;
        }
        self.window = None;
        self.show_active(false, cx);
        cx.notify();
        // The map that's alone in its process stays when the settings it led
        // to are closed.
        let alone = matches!(self.mode, Mode::Window(_));
        if alone && self.features.iter().any(Feature::is_open) {
            return;
        }
        // With the tray or the dock up, Dopamisk keeps running behind it.
        if self.tray.is_none() && !self.has_dock(cx) {
            cx.quit();
        }
    }

    /// A feature's window didn't open: with no other, there's nothing to
    /// run for.
    pub fn feature_failed(&self, cx: &mut Context<Self>) {
        if matches!(self.mode, Mode::Window(_)) {
            cx.quit();
        }
    }

    /// Quit Dopamisk, unless a screen is writing: then show the window,
    /// whose screen says what it's doing.
    fn quit(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.busy(cx) {
            eprintln!("Panel: not quitting while busy ({job})");
            self.open_window(cx);
            return;
        }
        if let Some(handle) = self.window {
            let _ = handle.update(cx, |_, window, cx| kit::commit_typing(window, cx));
        }
        let panel = cx.entity();
        cx.defer(move |cx| {
            panel.update(cx, |panel, cx| panel.flush(cx));
            cx.quit();
        });
    }

    /// Write an edit still waiting for its debounce.
    fn flush(&self, cx: &mut App) {
        self.shared.store.update(cx, |s, _| {
            let _ = s.flush();
        });
    }
}
