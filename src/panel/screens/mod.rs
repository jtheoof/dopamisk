//! The panel's screens, one file each, listed once in [`all`]. See the
//! screen pattern in the panel's module docs (`super`) and in
//! docs/gpui-panel.md.

mod alerts;
mod assets;
mod characters;
mod contracts;
mod display;
mod eve_settings;
mod fight;
mod find_characters;
mod group;
mod intel;
mod intel_card;
mod intel_pictures;
mod intel_rows;
mod intel_search;
mod intel_sources;
pub mod intel_window;
mod landing;
mod logins;
mod map;
mod mining;
mod mining_window;
mod monitor_canvas;
mod notifications;
mod opportunities;
mod ore_prices;
mod scanner;
mod session_names;
mod ship_symbols;
mod shortcuts;
mod site_sources;
mod sound_picker;
mod source_form;
mod tackled;
mod threats;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::{
    prelude::*, AnyElement, AnyView, App, Context, Entity, Render, SharedString, Subscription,
    Window,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::contracts::Contracts;
use super::copying::Copying;
use super::crew::Crew;
use super::eve_notifications::EveNotifications;
use super::happened::Happened;
use super::history::{Arrival, Place};
use super::intel::Intel;
use super::intel_sources::IntelSources;
use super::kit::Groups;
use super::lineup::Lineup;
use super::logins::Logins;
use super::mining::Mining;
use super::pilots::Known;
use super::places::Places;
use super::projects::Projects;
use super::standings::Standings;
use super::store::Store;
use super::structures::Structures;
use super::tackled::Tackled;
use super::timers::Timers;
use super::waypoints::Waypoints;
use crate::config::{Config, LiveSettings};
use crate::eve_settings::accounts::Accounts;
use crate::feed::News;
use crate::panel_bridge::UiRequest;
use crate::version_check::UpdateStatus;
pub use eve_settings::files::{names_in_order, others, Other};
pub use eve_settings::Unsaved;
use group::Group;
pub use threats::Regions;

/// The tabs of Settings, left to right: a screen each, or several (see
/// [`group`]).
pub fn all(shared: &Shared, cx: &mut App) -> Vec<Rc<dyn AnyScreen>> {
    // Each a column.
    let intel = vec![
        vec![new::<intel::Intel>(shared, cx)],
        vec![new::<threats::Threats>(shared, cx)],
    ];
    vec![
        new::<characters::Characters>(shared, cx),
        new::<display::Display>(shared, cx),
        new::<shortcuts::Shortcuts>(shared, cx),
        Group::tab("Intel", intel, cx),
        new::<alerts::Alerts>(shared, cx),
        new::<mining::MiningSources>(shared, cx),
        new::<eve_settings::EveSettings>(shared, cx),
    ]
}

/// The features with windows of their own, in the default order of the dock
/// and of the Main Window. Each has a key,
/// which the config keeps the player's order by: never change one.
pub fn windows(shared: &Shared, cx: &mut App) -> Vec<(&'static str, Rc<dyn AnyScreen>)> {
    vec![
        ("map", new::<map::Map>(shared, cx)),
        ("intel", new::<intel_window::IntelWindow>(shared, cx)),
        ("intel-scanner", new::<scanner::Scanner>(shared, cx)),
        (
            "notifications",
            new::<notifications::Notifications>(shared, cx),
        ),
        ("mining", new::<mining_window::MiningWindow>(shared, cx)),
        (
            "opportunities",
            new::<opportunities::Opportunities>(shared, cx),
        ),
        ("contracts", new::<contracts::Contracts>(shared, cx)),
        ("assets", new::<assets::Assets>(shared, cx)),
    ]
}

/// A screen of Settings, or a feature in its own window: its state, which
/// lives as long as the app, and its view, rebuilt in each window the panel
/// opens.
pub trait Screen: Sized + 'static {
    /// What it's called, in Title Case: on its tab, if it has one to
    /// itself, and in links to it.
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

    /// What else links call it: the titles of parts of it.
    const ALSO: &'static [&'static str] = &[];

    /// The size of its window the first time, for a feature with one.
    const DEFAULT_SIZE: (u32, u32) = (480, 600);
    /// Whether a screen of Settings fills the room under the tabs, as a
    /// feature does its window: it sets its margins, and scrolls what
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

    /// Whether a form of it is open that has all of its tab for itself, also
    /// when it shares the tab with others. A change of it has to notify.
    fn has_the_tab(&self, _cx: &App) -> bool {
        false
    }

    /// The way back to a form that was left with changes, for a screen that
    /// shares its tab: a line that stays over all of it. A change of it has to
    /// notify.
    fn unsaved(&self, _cx: &App) -> Option<AnyElement> {
        None
    }

    /// Whether it has a page of this title, for a screen with several.
    fn has_page(_title: &str) -> bool {
        false
    }

    /// A link leads to one of them: show it.
    fn show_page(&mut self, _title: &str, _cx: &mut Context<Self>) {}

    /// What's in the menu behind its window's `⋮`, for a feature: how the
    /// window looks first (docs/design.md, Window menu). There's no `⋮`
    /// without anything. The window looks again when the screen notifies.
    fn menu(&self, _cx: &App) -> Groups {
        Groups::new()
    }

    /// The tabs in its window's title bar, in the place of the title, and
    /// the one picked. A change of it has to notify.
    fn tabs(&self) -> Option<(Vec<&'static str>, usize)> {
        None
    }

    fn pick_tab(&mut self, _tab: usize, _cx: &mut Context<Self>) {}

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

    /// Changes to EVE's files that would be gone with the window: it's asked
    /// what to do with them before it closes.
    fn unsaved_files(&self, _cx: &App) -> Option<Unsaved> {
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
    /// The order of my characters, in every list of them.
    pub lineup: Entity<Lineup>,
    /// Who's a friend, and who isn't.
    pub standings: Entity<Standings>,
    /// What EVE notifies my characters of.
    pub eve: Entity<EveNotifications>,
    /// The projects of my characters' corporations.
    pub projects: Entity<Projects>,
    /// My characters' contracts.
    pub contracts: Entity<Contracts>,
    /// The structures of the systems that were looked at.
    pub structures: Entity<Structures>,
    /// The timers of Sovereignty Hubs.
    pub timers: Entity<Timers>,
    /// Setting destinations in the game.
    pub waypoints: Entity<Waypoints>,
    /// The places of my characters, by system.
    pub places: Entity<Places>,
    /// What was found out about the pilots shown.
    pub pilots: Entity<Known>,
    /// Sites to mine, and when they're back.
    pub mining: Entity<Mining>,
    /// What's drawn over the game.
    pub crew: Entity<Crew>,
    /// Who of mine is held.
    pub tackled: Entity<Tackled>,
    /// What the buttons put on the clipboard that copy a text.
    pub copying: Entity<Copying>,
    /// Where the threat watchers look, and what they see there.
    pub regions: Entity<Regions>,
}

impl Shared {
    /// The config as it is now (with edits not written yet).
    pub fn config<'a>(&self, cx: &'a App) -> &'a Config {
        self.store.read(cx).config()
    }

    /// Whether the Mining window is open.
    pub fn mines(&self, cx: &App) -> bool {
        self.mining.read(cx).watched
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
        f(&mut self.live.lock().unwrap_or_else(|e| e.into_inner()));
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

/// A screen behind its type, for the panel to hold them together.
pub trait AnyScreen {
    /// What it's called now: a feature of which there are several says which.
    fn title(&self, cx: &App) -> SharedString;
    /// Whether it is the screen of this title, or has it.
    fn holds(&self, title: &str, cx: &App) -> bool {
        self.title(cx) == title
    }
    /// A link leads to the screen of this title, which it has: show where
    /// that is.
    fn lead_to(&self, _title: &str, _cx: &mut App) {}
    fn icon(&self) -> Icon;
    fn news(&self, cx: &App) -> News;
    fn has_the_tab(&self, cx: &App) -> bool;
    fn unsaved(&self, cx: &App) -> Option<AnyElement>;
    fn default_size(&self) -> (u32, u32);
    fn fills(&self) -> bool;
    fn view(&self, shared: &Shared, window: &mut Window, cx: &mut App) -> AnyView;
    fn shown(&self, visible: bool, cx: &mut App);
    fn request(&self, request: &UiRequest, cx: &mut App);
    fn opens_for(&self, request: &UiRequest) -> bool;
    fn busy(&self, cx: &App) -> Option<&'static str>;
    fn unsaved_files(&self, _cx: &App) -> Option<Unsaved> {
        None
    }
    fn menu(&self, cx: &App) -> Groups;
    fn tabs(&self, _cx: &App) -> Option<(Vec<&'static str>, usize)> {
        None
    }
    fn pick_tab(&self, _tab: usize, _cx: &mut App) {}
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

    fn holds(&self, title: &str, cx: &App) -> bool {
        AnyScreen::title(self, cx) == title || S::ALSO.contains(&title) || S::has_page(title)
    }

    fn lead_to(&self, title: &str, cx: &mut App) {
        if S::has_page(title) {
            self.update(cx, |s, cx| s.show_page(title, cx));
        }
    }

    fn icon(&self) -> Icon {
        S::icon()
    }

    fn news(&self, cx: &App) -> News {
        self.read(cx).news(cx)
    }

    fn has_the_tab(&self, cx: &App) -> bool {
        self.read(cx).has_the_tab(cx)
    }

    fn unsaved(&self, cx: &App) -> Option<AnyElement> {
        self.read(cx).unsaved(cx)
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

    fn unsaved_files(&self, cx: &App) -> Option<Unsaved> {
        self.read(cx).unsaved_files(cx)
    }

    fn menu(&self, cx: &App) -> Groups {
        self.read(cx).menu(cx)
    }

    fn tabs(&self, cx: &App) -> Option<(Vec<&'static str>, usize)> {
        self.read(cx).tabs()
    }

    fn pick_tab(&self, tab: usize, cx: &mut App) {
        self.update(cx, |s, cx| s.pick_tab(tab, cx));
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
