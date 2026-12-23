//! The panel's screens, one file each, listed once in [`all`]. See the
//! screen pattern in the panel's module docs (`super`) and in
//! docs/gpui-panel.md.

mod alerts;
mod assets;
mod characters;
mod display;
mod hotkeys;
mod intel;
mod intel_card;
mod intel_pictures;
mod intel_rows;
mod intel_search;
mod intel_sources;
pub mod intel_window;
mod logins;
mod map;
mod mining;
mod scanner;
mod ship_symbols;
mod source_form;
mod sync;
mod threats;

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::{prelude::*, AnyView, App, Context, Entity, Render, SharedString, Subscription, Window};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::eve_notifications::EveNotifications;
use super::happened::Happened;
use super::history::{Arrival, Place};
use super::intel::Intel;
use super::intel_sources::IntelSources;
use super::kit::Groups;
use super::logins::Logins;
use super::mining::Mining;
use super::pilots::Known;
use super::standings::Standings;
use super::store::Store;
use super::waypoints::Waypoints;
use crate::config::{Config, LiveSettings};
use crate::eve_settings::accounts::Accounts;
use crate::feed::News;
use crate::panel_bridge::UiRequest;
use crate::version_check::UpdateStatus;
pub use threats::Regions;

/// The screens in the order of the sidebar. One line each.
pub fn all(shared: &Shared, cx: &mut App) -> Vec<Rc<dyn AnyScreen>> {
    vec![
        new::<display::Display>(shared, cx),
        new::<characters::Characters>(shared, cx),
        new::<hotkeys::Hotkeys>(shared, cx),
        new::<sync::Sync>(shared, cx),
        new::<threats::Threats>(shared, cx),
        new::<intel::Intel>(shared, cx),
        new::<alerts::Alerts>(shared, cx),
        new::<mining::MiningSources>(shared, cx),
    ]
}

/// The features with windows of their own, in the default order of the dock
/// and of the sidebar, where they're below the screens. Each has a key,
/// which the config keeps the player's order by: never change one.
pub fn windows(shared: &Shared, cx: &mut App) -> Vec<(&'static str, Rc<dyn AnyScreen>)> {
    vec![
        ("map", new::<map::Map>(shared, cx)),
        ("intel", new::<intel_window::IntelWindow>(shared, cx)),
        ("intel-scanner", new::<scanner::Scanner>(shared, cx)),
        ("assets", new::<assets::Assets>(shared, cx)),
    ]
}

/// A screen of the panel, or a feature in its own window: its state, which lives as long as the app,
/// and its view, rebuilt in each window the panel opens.
pub trait Screen: Sized + 'static {
    /// The sidebar label, in Title Case.
    const TITLE: &'static str;
    const ICON: IconName;
    /// The icon, for a screen whose own isn't one of the set.
    fn icon() -> Icon {
        Icon::new(Self::ICON)
    }

    /// What it's called, if not always the same.
    fn title(&self) -> SharedString {
        Self::TITLE.into()
    }

    /// The size of its window the first time, for a feature with one.
    const DEFAULT_SIZE: (u32, u32) = (480, 600);
    /// Whether a screen of the panel fills its window beside the sidebar,
    /// as a feature does its own: it sets its margins, and scrolls what
    /// needs it itself.
    const FILLS: bool = false;
    /// The screen in one window: its widgets' own state and its look.
    type View: Render;

    /// Build the state, once, when the panel starts (window or not).
    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self;

    /// Build the view, each time the panel's window opens.
    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self::View>,
    ) -> Self::View;

    /// The screen was shown (its tab picked, with the window open) or
    /// hidden: start or stop what only matters while it's seen.
    fn shown(&mut self, _visible: bool, _cx: &mut Context<Self>) {}

    /// A request from the tray or the daemon (see `panel_bridge`). The
    /// panel handles Open, TogglePreviews and Quit; screens get the rest.
    fn request(&mut self, _request: &UiRequest, _cx: &mut Context<Self>) {}

    /// Whether a request also opens the feature's window, or the panel at
    /// this screen, or raises it.
    fn opens_for(_request: &UiRequest) -> bool {
        false
    }

    /// How much in it the player hasn't seen, shown on its icon. The panel
    /// draws it again when `shared.happened` changes.
    fn news(&self, _cx: &App) -> News {
        News::default()
    }

    /// What's in the menu behind its window's `⋮`, for a feature: how the
    /// window looks first (docs/design.md, Window menu). There's no `⋮`
    /// without anything. The window looks again when the screen notifies.
    fn menu(&self, _cx: &App) -> Groups {
        Groups::new()
    }

    /// Where one is in it, to go back to, if it has more than one place. A
    /// change of it has to notify.
    fn place(&self, _cx: &App) -> Place {
        Place::default()
    }

    /// Go to one of its places again, as it was left: nothing is saved by
    /// it, and nothing lost.
    fn go(&mut self, _to: &Place, _cx: &mut Context<Self>) -> Arrival {
        Arrival::There
    }

    /// The place `last` was just left: the same, with what changed since the
    /// screen notified, if it keeps some.
    fn left(&self, last: &Place, _cx: &App) -> Place {
        last.clone()
    }

    /// What the screen is writing, while it is: the window won't close
    /// and the panel won't quit meanwhile.
    fn busy(&self) -> Option<&'static str> {
        None
    }
}

/// What every screen gets: the config store, the settings the previews
/// read live, and what the panel knows about its surroundings.
#[derive(Clone)]
pub struct Shared {
    pub store: Entity<Store>,
    pub live: Arc<Mutex<LiveSettings>>,
    pub status: Entity<Status>,
    /// What the intel channels say, and where the characters are.
    pub intel: Entity<Intel>,
    /// Who's in Local where somebody watches, from websites.
    pub sources: Entity<IntelSources>,
    /// What happened lately.
    pub happened: Entity<Happened>,
    /// Who is logged in with EVE.
    pub logins: Entity<Logins>,
    /// Who's a friend, and who isn't.
    pub standings: Entity<Standings>,
    /// What EVE notifies my characters of.
    pub eve: Entity<EveNotifications>,
    /// Setting destinations in the game.
    pub waypoints: Entity<Waypoints>,
    /// What was found out about the pilots shown.
    pub pilots: Entity<Known>,
    /// Sites to mine, and when they're back.
    pub mining: Entity<Mining>,
    /// Where the threat watchers look, and what they see there.
    pub regions: Entity<Regions>,
}

impl Shared {
    /// The config as it is now (with edits not written yet).
    pub fn config<'a>(&self, cx: &'a App) -> &'a Config {
        self.store.read(cx).config()
    }

    /// Change the config: at once for every screen (observe `store`), in
    /// config.toml once edits stop. `edit` must set only what changed:
    /// capture the new value, as in `move |c| c.show_previews = on`.
    pub fn edit(&self, cx: &mut App, edit: impl Fn(&mut Config) + Send + 'static) {
        self.store.update(cx, |store, cx| {
            store.edit(edit);
            cx.notify();
        });
    }

    /// Push a change to the running previews now (they read
    /// `LiveSettings`, not config.toml). Save it with `edit` too.
    pub fn live(&self, f: impl FnOnce(&mut LiveSettings)) {
        if let Ok(mut live) = self.live.lock() {
            f(&mut live);
        }
    }

    /// The EVE accounts as they are on disk now.
    pub fn accounts(&self, cx: &App) -> Result<Accounts, String> {
        self.store.read(cx).accounts()
    }
}

/// What the panel knows about its surroundings, for screens to show.
pub struct Status {
    /// Why the tray icon couldn't be shown, while "keep running in the
    /// tray" is on.
    pub tray_error: Option<String>,
    /// Whether restacking EVE windows works here (not on GNOME Wayland).
    pub restack_supported: bool,
    /// Whether a daemon runs with this panel (`dopamisk start`), or this
    /// is the window alone (`dopamisk panel`).
    pub with_daemon: bool,
    /// Whether a feature's window runs by itself (`dopamisk map`): no
    /// other may open.
    pub one_window: bool,
    /// The version check's answer, once it came.
    pub update: Option<UpdateStatus>,
}

/// A screen behind its type, for the panel to hold the five together.
pub trait AnyScreen {
    /// What it's called now: a feature of which there are several says which.
    fn title(&self, cx: &App) -> SharedString;
    fn icon(&self) -> Icon;
    fn news(&self, cx: &App) -> News;
    fn default_size(&self) -> (u32, u32);
    fn fills(&self) -> bool;
    fn view(&self, shared: &Shared, window: &mut Window, cx: &mut App) -> AnyView;
    fn shown(&self, visible: bool, cx: &mut App);
    fn request(&self, request: &UiRequest, cx: &mut App);
    fn opens_for(&self, request: &UiRequest) -> bool;
    fn busy(&self, cx: &App) -> Option<&'static str>;
    fn menu(&self, cx: &App) -> Groups;
    fn place(&self, cx: &App) -> Place;
    fn go(&self, to: &Place, cx: &mut App) -> Arrival;
    fn left(&self, last: &Place, cx: &App) -> Place;
    /// Call `changed` when the screen's state notifies.
    fn observe(&self, changed: Box<dyn Fn(&mut App)>, cx: &mut App) -> Subscription;
}

fn new<S: Screen>(shared: &Shared, cx: &mut App) -> Rc<dyn AnyScreen> {
    let shared = shared.clone();
    Rc::new(cx.new(|cx| S::new(&shared, cx)))
}

impl<S: Screen> AnyScreen for Entity<S> {
    fn title(&self, cx: &App) -> SharedString {
        self.read(cx).title()
    }

    fn icon(&self) -> Icon {
        S::icon()
    }

    fn news(&self, cx: &App) -> News {
        self.read(cx).news(cx)
    }

    fn default_size(&self) -> (u32, u32) {
        S::DEFAULT_SIZE
    }

    fn fills(&self) -> bool {
        S::FILLS
    }

    fn view(&self, shared: &Shared, window: &mut Window, cx: &mut App) -> AnyView {
        let state = self.clone();
        cx.new(|cx| S::view(state, shared, window, cx)).into()
    }

    fn shown(&self, visible: bool, cx: &mut App) {
        self.update(cx, |s, cx| s.shown(visible, cx));
    }

    fn request(&self, request: &UiRequest, cx: &mut App) {
        self.update(cx, |s, cx| s.request(request, cx));
    }

    fn opens_for(&self, request: &UiRequest) -> bool {
        S::opens_for(request)
    }

    fn busy(&self, cx: &App) -> Option<&'static str> {
        self.read(cx).busy()
    }

    fn menu(&self, cx: &App) -> Groups {
        self.read(cx).menu(cx)
    }

    fn place(&self, cx: &App) -> Place {
        self.read(cx).place(cx)
    }

    fn go(&self, to: &Place, cx: &mut App) -> Arrival {
        self.update(cx, |s, cx| s.go(to, cx))
    }

    fn left(&self, last: &Place, cx: &App) -> Place {
        self.read(cx).left(last, cx)
    }

    fn observe(&self, changed: Box<dyn Fn(&mut App)>, cx: &mut App) -> Subscription {
        cx.observe(self, move |_, cx| changed(cx))
    }
}
