//! The panel as an app: the window (opened, closed to the tray, opened
//! again), the tray icon, requests from the tray and the daemon, the
//! config store's timers, and the screens' states, which outlive the
//! window.

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui::{prelude::*, App, Context, Entity, Global, QuitMode, Window, WindowId};
use gpui_base::{set_reduce_motion_preference, ReduceMotionPreference};

use super::contracts::Contracts;
use super::copying::Copying;
use super::crew::Crew;
use super::dock::Dock;
use super::eve_notifications::EveNotifications;
use super::happened::Happened;
use super::intel::Intel;
use super::intel_sources::IntelSources;
use super::leave::Leave;
use super::lineup::Lineup;
use super::logins::Logins;
use super::mining::Mining;
use super::pilots::Known;
use super::places::Places;
use super::projects::Projects;
use super::reopen::Reopen;
use super::screens::{self, AnyScreen, Regions, Shared, Status};
use super::standings::Standings;
use super::store::Store;
use super::structures::Structures;
use super::tackled::Tackled;
use super::timers::Timers;
use super::waypoints::Waypoints;
use super::windows::{Feature, FeatureId, Own, Owned};
use super::{kit, layer, motion, theme};
use crate::alerts::{kind::Kind, shortcut};
use crate::config::{self, Config, DockSide, LiveSettings};
use crate::local_scan;
use crate::panel_bridge::{self, UiRequest};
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
    /// `dopamisk restart`: the same, going on where it was, so with its
    /// windows also when it starts hidden. With the process ID of the old
    /// one while `hand_over` puts these windows in the places of its own.
    Restarted(Option<i32>),
    /// `dopamisk panel`: the window alone, for development. No tray
    /// (it would show on the desktop's real tray), and closing quits.
    Alone,
    /// `dopamisk map` when no Dopamisk runs: only the feature's window
    /// this request opens. Closing it quits.
    Window(UiRequest),
}

impl Mode {
    pub fn with_daemon(self) -> bool {
        matches!(self, Mode::WithDaemon | Mode::Restarted(_))
    }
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
            motion::follow(cx);
            let app = cx.new(|cx| Panel::new(store, live, mode, cx));
            cx.set_global(PanelGlobal(app.clone()));
            app.update(cx, |app, cx| app.start(cx));
        });
    Ok(())
}

/// Keeps the panel alive for as long as the app runs.
struct PanelGlobal(Entity<Panel>);

impl Global for PanelGlobal {}

/// Open Settings at a screen, by its title, not its tab's: for a feature's
/// window to lead to its settings.
pub fn show_screen(title: &'static str, cx: &mut App) {
    let Some(panel) = cx.try_global::<PanelGlobal>().map(|g| g.0.clone()) else {
        return;
    };
    // The screen asking may be the panel's: not while it's updated.
    cx.defer(move |cx| {
        panel.update(cx, |panel, cx| panel.show(title, cx));
    });
}

pub struct Panel {
    pub shared: Shared,
    /// The tabs of Settings.
    pub screens: Vec<Rc<dyn AnyScreen>>,
    /// The tab shown, an index in `screens`.
    pub active: usize,
    /// What's asked before Settings closes, over it.
    pub leaving: Option<Entity<Leave>>,
    /// The features with windows of their own, in the default order: see
    /// `ordered_features`.
    pub features: Vec<Feature>,
    /// Settings and the Main Window, while they're open.
    pub owned: Owned,
    /// Dopamisk is to show itself once it's known whether there's a dock.
    first_waits: bool,
    /// The features as a bar along a screen's edge, if it's wanted.
    pub dock: Dock,
    pub(super) tray: Option<crate::tray::Tray>,
    /// Whether the tray icon was wanted when last looked at.
    tray_wanted: bool,
    pub mode: Mode,
    /// The windows open, for the next start.
    pub reopen: Reopen,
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
            with_daemon: mode.with_daemon(),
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
        let pilots = cx.new(|_| Known::default());
        let crew = Crew::start(&store, &mining, &logins, !alone, cx);
        let waypoints = Waypoints::new(&intel, cx);
        let lineup = Lineup::start(&store, &logins, &intel, cx);
        let copying = cx.new(|_| Copying::default());
        let shared = Shared {
            tackled: Tackled::start(&store, &intel, &logins, &crew, &copying, cx),
            copying,
            crew,
            store: store.clone(),
            live,
            status,
            happened: Happened::start(&store, &intel, &mining, &sources, &standings, &eve, cx),
            eve,
            sources,
            standings,
            mining,
            intel,
            logins: logins.clone(),
            projects: Projects::new(&logins, cx),
            contracts: Contracts::new(&logins, cx),
            structures: Structures::new(&logins, cx),
            timers: Timers::new(cx),
            waypoints,
            places: Places::new(&logins, &lineup, cx),
            pilots,
            regions: cx.new(|cx| Regions::new(&store, &lineup, cx)),
            lineup,
        };
        let screens = screens::all(&shared, cx);
        let features = screens::windows(&shared, cx);
        let last = shared.config(cx).screen.as_ref();
        let last = screens
            .iter()
            .position(|s| last.is_some_and(|l| s.holds(l, cx)));
        let config = shared.config(cx);
        let mut previews = (config.theme.clone(), config.preview_colors.clone());
        let subs = vec![
            // "Keep running in the tray" may be switched on or off.
            // And the dock moved, or its screen unplugged.
            cx.observe(&store, move |panel, _, cx| {
                let config = panel.shared.config(cx);
                if let Some(scanner) = local_scan::shared() {
                    scanner.set_alerts(&config.alerts, true);
                }
                let now = (config.theme.clone(), config.preview_colors.clone());
                if now != previews {
                    previews = now;
                    config.log_preview_theme();
                }
                panel.color_previews(cx);
                panel.sync_tray(cx);
                panel.sync_dock(cx);
            }),
            // Another is picked, or it's changed in EVE.
            cx.observe_global::<theme::Theme>(|panel, cx| panel.color_previews(cx)),
            cx.observe(&layer::screens(cx), |panel, _, cx| {
                panel.sync_dock(cx);
                if panel.first_waits {
                    panel.open_first(cx);
                }
            }),
            cx.on_window_closed(|cx, id| {
                if let Some(panel) = cx.try_global::<PanelGlobal>().map(|g| g.0.clone()) {
                    panel.update(cx, |panel, cx| panel.window_closed(id, cx));
                }
            }),
        ];
        let panel = Panel {
            shared,
            screens,
            active: last.unwrap_or(0),
            leaving: None,
            features: (features.into_iter().enumerate())
                .map(|(i, (key, screen))| Feature::new(FeatureId(i), key, screen))
                .collect(),
            owned: Owned::default(),
            first_waits: false,
            dock: Dock::default(),
            tray: None,
            tray_wanted: false,
            mode,
            reopen: Reopen::default(),
            last_live,
            _subs: subs,
        };
        panel.color_previews(cx);
        panel
    }

    /// Give the previews and the client list the colours of the windows.
    fn color_previews(&self, cx: &App) {
        let config = self.shared.config(cx);
        let theme = config.preview_theme(Some(&theme::shown(cx).seeds));
        self.shared.live(|l| l.theme = theme);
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
        if !self.reopen(hidden, cx) && !hidden {
            self.open_first(cx);
            if config::was_created() {
                // Nothing is set up yet: begin with the characters.
                self.show("Characters", cx);
            }
        }
        self.keep_open(cx);
        self.wait_for_old(cx);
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
            UiRequest::Open => self.open_first(cx),
            UiRequest::OpenSettings => self.open_own(Own::Settings, cx),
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
            UiRequest::ToggleThreats => {
                if let Some(on) = shortcut::flip(&self.shared.config(cx).alerts) {
                    self.shared
                        .edit(cx, move |c| c.alerts.switch_kind(Kind::Threat, on));
                }
            }
            UiRequest::HandOver => self.hand_over(cx),
            UiRequest::TrayChanged => self.sync_dock(cx),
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
                    self.open_own(Own::Settings, cx);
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
        crate::version_check::follow(self.shared.config(cx).check_for_new_versions);
        self.look_where(cx);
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

    pub fn has_tray(&self) -> bool {
        self.tray.is_some()
    }

    /// Show or remove the tray icon to match "keep running in the tray".
    fn sync_tray(&mut self, cx: &mut Context<Self>) {
        if !self.mode.with_daemon() {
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

    /// What Dopamisk opens when it's started, or asked to show itself: the
    /// Main Window, or Settings where the dock does what that's for.
    fn open_first(&mut self, cx: &mut Context<Self>) {
        let wants_dock = self.shared.config(cx).dock.side != DockSide::Off;
        // Whether there can be one is known a moment after the start.
        self.first_waits = wants_dock && layer::screens(cx).read(cx).supported().is_none();
        if self.first_waits {
            return;
        }
        match self.has_dock(cx) {
            true => self.open_own(Own::Settings, cx),
            false => self.open_own(Own::Main, cx),
        }
    }

    /// Open Settings at a screen, by its title: the tab it's on, scrolled to
    /// it.
    fn show(&mut self, title: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.screens.iter().position(|s| s.holds(title, cx)) {
            self.screens[i].clone().lead_to(title, cx);
            self.select(i, cx);
        }
        self.open_own(Own::Settings, cx);
    }

    /// Show another tab.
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

    pub fn show_active(&self, visible: bool, cx: &mut App) {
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

    /// Close Settings, its own button or the desktop's: refused while a
    /// screen writes (closing mid-Apply would leave the settings half
    /// written). Saves first, what's being typed included, and asks about
    /// what's only saved by hand.
    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(job) = self.busy(cx) {
            eprintln!("Panel: not closing while busy ({job})");
            return;
        }
        kit::commit_typing(window, cx);
        let panel = cx.entity();
        window.defer(cx, move |window, cx| {
            panel.update(cx, |panel, cx| {
                if !panel.ask(false, window, cx) {
                    panel.leave(false, window, cx);
                }
            });
        });
    }

    /// Ask what to do with changes to EVE's files that aren't saved, in
    /// Settings' window. Whether there are any.
    fn ask(&mut self, quits: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(leaving) = &self.leaving {
            leaving.update(cx, |l, _| l.quits |= quits);
            return true;
        }
        let all = self.screens.iter().enumerate();
        let found = all
            .filter_map(|(i, s)| Some((i, s.unsaved_files(cx)?)))
            .next();
        let Some((screen, unsaved)) = found else {
            return false;
        };
        let panel = cx.entity();
        let new = cx.new(|cx| Leave::new(panel, unsaved, screen, quits, window, cx));
        self.leaving = Some(new);
        cx.notify();
        true
    }

    /// Close Settings, or quit: nothing is left to ask.
    pub fn leave(&mut self, quits: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = None;
        self.flush(cx);
        match quits {
            true => {
                self.reopen.stop();
                cx.quit();
            }
            false => window.remove_window(),
        }
    }

    /// Settings stays open after all, on the tab `at` if there's something to
    /// see there.
    pub fn stay(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        self.leaving = None;
        if let Some(at) = at {
            self.select(at, cx);
        }
        cx.notify();
    }

    fn window_closed(&mut self, id: WindowId, cx: &mut Context<Self>) {
        let ours =
            !self.dock_closed(id, cx) && (self.feature_closed(id, cx) || self.own_closed(id, cx));
        if ours {
            self.keep_open(cx);
            self.quit_after_last(cx);
        }
    }

    /// Quit if no window is left, unless the tray or the dock is there to
    /// open another. While a screen is writing, that one opens again.
    pub fn quit_after_last(&mut self, cx: &mut Context<Self>) {
        if !self.has_window() && self.tray.is_none() && !self.has_dock(cx) {
            self.quit(cx);
        }
    }

    /// The same once nothing is being written, for when no window opens: one
    /// that shows what's written wouldn't either.
    pub fn quit_once_idle(&mut self, cx: &mut Context<Self>) {
        if self.busy(cx).is_none() {
            return self.quit_after_last(cx);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |panel, cx| panel.quit_once_idle(cx));
        })
        .detach();
    }

    /// Quit Dopamisk, unless a screen is writing: then show that one, which
    /// says what it's doing. What isn't saved is asked about in Settings.
    pub fn quit(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.busy(cx) {
            eprintln!("Panel: not quitting while busy ({job})");
            let writes = |s: &dyn AnyScreen| s.busy(cx).is_some();
            if let Some(i) = self.screens.iter().position(|s| writes(s.as_ref())) {
                self.select(i, cx);
                self.open_own(Own::Settings, cx);
            } else if let Some(f) = self.features.iter().find(|f| writes(f.screen.as_ref())) {
                self.open_feature(f.id, cx);
            }
            return;
        }
        let settings = self.own_window(Own::Settings);
        if let Some(handle) = settings {
            let _ = handle.update(cx, |_, window, cx| kit::commit_typing(window, cx));
        }
        let panel = cx.entity();
        cx.defer(move |cx| {
            let asks = settings.is_some_and(|handle| {
                let ask = |window: &mut Window, cx: &mut App| {
                    panel.update(cx, |p, cx| p.ask(true, window, cx))
                };
                (handle.update(cx, |_, window, cx| ask(window, cx))).unwrap_or(false)
            });
            if asks {
                return panel.update(cx, |p, cx| p.open_own(Own::Settings, cx));
            }
            panel.update(cx, |panel, cx| {
                panel.flush(cx);
                panel.reopen.stop();
            });
            cx.quit();
        });
    }

    /// Write an edit still waiting for its debounce, and what else waits.
    pub fn flush(&self, cx: &mut App) {
        self.shared.happened.update(cx, |h, _| h.keep_now());
        self.shared.store.update(cx, |s, _| {
            let _ = s.flush();
        });
    }
}
