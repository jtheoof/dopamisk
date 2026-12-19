//! The map: all of New Eden, a region to a tab, or the systems near one,
//! with the characters, the intel, and systems coloured by what's asked
//! of them. What it works out is in `crate::map`; here are its state
//! (this file), its window (`view`), the drawing (`canvas`), the popups
//! over it (`popup`), the list of what was reported lately (`history`)
//! and the ships that turn around systems (`ships`).
//!
//! It follows the main character, the configured one or the first that's
//! logged in: the region's tab goes where they go, until another region
//! is opened by hand. Other windows show a system on it with
//! `panel_bridge::request(UiRequest::ShowOnMap(Some(id)))`.

mod canvas;
mod history;
mod popup;
mod ships;
mod symbols;
mod view;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, Context, Entity, Task, Window};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::alerts::rules::{Rule, When};
use crate::config::{MapIntel, MapSettings, Near};
use crate::eve_api::Api;
use crate::eve_data::{self, universe::Universe};
use crate::intel::positions::now;
use crate::intel::range::{self, Range};
use crate::intel::state::Known;
use crate::map::chart::{Camera, Chart, Kind};
use crate::map::colors::{Hollow, Inputs, Mode, Painted};
use crate::map::history::History;
use crate::map::intel::{self, Layer, NEW};
use crate::map::jump_range::{self, Ship};
use crate::map::mining::Sites;
use crate::map::popup::contains;
use crate::map::status::{Status, Timer};
use crate::mining::settings::Filter;
use crate::panel::intel::{AskedFor, News, Told};
use crate::panel::kit::icons;
use crate::panel::motion;
use crate::panel::pilots::Viewer;
use crate::panel::screens::intel_card::Look;
use crate::panel::tokens::Tokens;
use crate::panel_bridge::UiRequest;

/// Kills count as reported within so many jumps of my characters, if the
/// Intel Feed doesn't say how near: they come from all of New Eden.
const NEAR: u32 = 9;

/// How often the ages of the intel move on, and EVE may be asked again.
const TICK: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    NewEden,
    Nearby,
    /// By its ID.
    Region(u32),
}

/// Where the map looks, kept while its window is closed. The canvas
/// writes what it measured.
#[derive(Default)]
pub struct Lens {
    /// Where a chart was moved to; one that wasn't fits the window.
    cameras: HashMap<Kind, Camera>,
    /// A system to bring to the middle when next drawn, and how far left
    /// and up of it, in pixels, for what covers the map.
    look: Option<(usize, (f32, f32))>,
    origin: (f32, f32),
    size: (f32, f32),
    /// Where the names that open a region are in the window.
    regions: Vec<(u32, canvas::Area)>,
}

impl Lens {
    fn camera(&self, chart: &Chart) -> Camera {
        let fit = || Camera::fit(chart, self.size.0, self.size.1);
        self.cameras.get(&chart.kind).copied().unwrap_or_else(fit)
    }

    /// Bring the system asked for to the middle, once it's known how big
    /// the window is.
    fn go(&mut self, chart: &Chart) {
        if self.size.0 <= 0.0 {
            return;
        }
        let there = |(system, aside)| Some((chart.node(system)?, aside));
        if let Some((node, aside)) = self.look.take().and_then(there) {
            let close = self.camera(chart).close_to(chart.nodes[node].at, chart);
            self.cameras.insert(chart.kind, close.aside(aside));
        }
    }
}

/// Where jumps are shown from, and how far each system in range is.
type Reach = Option<(usize, HashMap<usize, f32>)>;

pub struct Map {
    shared: Shared,
    data: &'static Universe,
    settings: MapSettings,
    mode: Mode,
    ship: Ship,
    tab: Tab,
    /// The tabs after New Eden and Nearby.
    regions: Vec<u32>,
    /// The region's tab that following opened: it goes when they leave.
    followed: Option<u32>,
    follow: bool,
    /// The system Nearby is about, and the one jumps start from: where
    /// the main is unless one was typed.
    around: Option<usize>,
    from: Option<usize>,
    picked: Option<usize>,
    /// Where the main was when last looked at.
    home: Option<usize>,
    chart: Rc<Chart>,
    /// Kept: it takes longest to make.
    new_eden: Rc<Chart>,
    reach: Rc<Reach>,
    /// Sites to mine.
    sites: Rc<Sites>,
    painted: Rc<Painted>,
    known: Rc<Known>,
    intel: Rc<Layer>,
    /// The systems whose popup was closed, and when what it said then was
    /// reported: it opens by itself again for what's newer.
    closed: HashMap<usize, i64>,
    /// What was reported lately, kept up while the window is closed, and
    /// whether it's listed.
    history: History,
    listing: bool,
    status: Rc<Status>,
    timer: Timer,
    lens: Rc<RefCell<Lens>>,
    /// While the window is open.
    ticking: Option<Task<()>>,
    /// Nothing moves: the desktop asks for less motion, or hasn't said
    /// yet. It's asked while the window is open.
    still: bool,
    watching: Option<Task<()>>,
    _subs: Vec<gpui::Subscription>,
}

impl Screen for Map {
    const TITLE: &'static str = "Map";
    const ICON: IconName = icons::MAP;
    const DEFAULT_SIZE: (u32, u32) = (1280, 900);
    type View = view::MapView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let data = eve_data::universe();
        let settings = shared.config(cx).map.clone();
        let id = |name: &String| data.regions.iter().find(|r| r.name == *name).map(|r| r.id);
        let new_eden = Rc::new(Chart::new(data, Kind::NewEden));
        let subs = vec![
            cx.observe(&shared.intel, |map, _, cx| map.heard(cx)),
            cx.subscribe(&shared.intel, |map, _, news: &News, cx| map.came(news, cx)),
            cx.subscribe(&shared.intel, |map, _, asked: &AskedFor, cx| {
                map.asked_for(asked, cx)
            }),
            cx.observe(&shared.store, |map, _, cx| map.configured(cx)),
            cx.observe(&shared.mining, |map, mining, cx| {
                let sites = mining.read(cx).sites.clone();
                if !Rc::ptr_eq(&sites, &map.sites) {
                    map.sites = sites;
                    map.changed(cx);
                }
            }),
            // More about the pilots shown.
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
        ];
        let mut map = Map {
            shared: shared.clone(),
            data,
            mode: Mode::from_key(&settings.colors).unwrap_or(Mode::Security),
            ship: Ship::from_key(&settings.ship).unwrap_or(Ship::Capital),
            tab: Tab::NewEden,
            regions: settings.regions.iter().filter_map(id).collect(),
            settings,
            followed: None,
            follow: true,
            around: None,
            from: None,
            picked: None,
            home: None,
            chart: new_eden.clone(),
            new_eden,
            reach: Rc::default(),
            sites: shared.mining.read(cx).sites.clone(),
            painted: Rc::new(Painted {
                systems: Vec::new(),
                legend: Vec::new(),
                hollow: Hollow::default(),
            }),
            known: Rc::default(),
            intel: Rc::default(),
            closed: HashMap::new(),
            history: History::default(),
            listing: false,
            status: Rc::default(),
            timer: Timer::default(),
            lens: Rc::default(),
            ticking: None,
            still: true,
            watching: None,
            _subs: subs,
        };
        map.choose_intel(cx);
        map.work_out();
        map
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<view::MapView>,
    ) -> view::MapView {
        view::MapView::new(state, shared, window, cx)
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.ticking = visible.then(|| {
            cx.spawn(async move |this, cx| {
                let mut minute = 0;
                loop {
                    cx.background_executor().timer(TICK).await;
                    let there = this.update(cx, |map, cx| {
                        map.ask_status(cx);
                        // When sites are back is said in minutes.
                        let sites = map.mode == Mode::Mining && !map.sites.is_empty();
                        let next = now() / 60 != std::mem::replace(&mut minute, now() / 60);
                        if !map.intel.is_empty() || (sites && next) {
                            cx.notify();
                        }
                    });
                    if there.is_err() {
                        break;
                    }
                }
            })
        });
        self.watching = visible.then(|| {
            cx.spawn(async move |this, cx| {
                motion::watch(|less| {
                    let _ = this.update(cx, |map, cx| {
                        map.still = less;
                        cx.notify();
                    });
                })
                .await
            })
        });
        if visible {
            self.ask_status(cx);
        }
        self.shared.pilots.update(cx, |known, cx| match visible {
            true => known.open(Viewer::Map, cx),
            false => known.close(Viewer::Map),
        });
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        let UiRequest::ShowOnMap(at) = request else {
            return;
        };
        if at.is_some() && self.home.is_none() {
            // `dopamisk map NAME`: where the main is comes out later, and
            // mustn't take its place.
            self.follow = false;
        }
        match at {
            None => self.set_follow(true, cx),
            Some(id) if self.data.region(*id).is_some() => self.open(Tab::Region(*id), cx),
            Some(id) => {
                if let Some(system) = self.data.systems.iter().position(|s| s.id == *id) {
                    self.show(system, cx);
                }
            }
        }
    }

    fn opens_for(request: &UiRequest) -> bool {
        matches!(request, UiRequest::ShowOnMap(_))
    }
}

impl Map {
    /// The character followed, and the system they're in.
    fn main(&self, cx: &gpui::App) -> Option<(String, usize)> {
        let positions = &self.shared.intel.read(cx).positions;
        let main = self.shared.config(cx).main_character.as_ref();
        (positions.iter().find(|(name, _)| Some(name) == main))
            .or_else(|| positions.first())
            .cloned()
    }

    fn region_of(&self, system: usize) -> u32 {
        self.data.systems[system].region
    }

    fn is_on_map(&self, system: usize) -> bool {
        self.data.systems[system].map.is_some()
    }

    fn tabs(&self) -> Vec<Tab> {
        let regions = self.regions.iter().copied().map(Tab::Region);
        [Tab::NewEden, Tab::Nearby]
            .into_iter()
            .chain(regions)
            .collect()
    }

    /// Something was heard, or a character moved.
    fn heard(&mut self, cx: &mut Context<Self>) {
        let known = self.shared.intel.read(cx).known.clone();
        if !Rc::ptr_eq(&known, &self.known) {
            self.intel = Rc::new(intel::layer(&known, self.data, eve_data::types()));
            self.known = known;
            let intel = &self.intel;
            (self.closed).retain(|system, _| intel.contains_key(system));
        }
        self.choose_intel(cx);
        self.arrived(cx);
        self.work_out();
        cx.notify();
    }

    /// List the intel that's asked for, and open popups for it. Whether
    /// that's other intel than before.
    fn choose_intel(&mut self, cx: &gpui::App) -> bool {
        let intel = self.shared.intel.read(cx);
        let range = Range::new(self.shared.config(cx), &intel.positions);
        (self.history).choose(self.settings.intel, range, &intel.jumps)
    }

    /// Reports and kills came, for the history.
    fn came(&mut self, news: &News, cx: &mut Context<Self>) {
        self.choose_intel(cx);
        if news.restart {
            self.history.restart();
        }
        let now = now();
        for heard in &news.heard {
            let system = heard.sense.moved_to.or(heard.system);
            if let Some(system) = system.filter(|&s| self.is_on_map(s)) {
                (self.history).report(heard.report.time, system, &heard.sense, now);
            }
        }
        let jumps = self.shared.intel.read(cx).jumps.clone();
        for kill in &news.kills {
            if !self.is_on_map(kill.system) {
                continue;
            }
            let near = jumps.get(&kill.system).is_some_and(|&n| n <= NEAR)
                || (self.history.range().near != Near::Everywhere
                    && self.history.is_near(kill.system));
            // They're often known a minute or two late, when no popup
            // opens for them either.
            let counts = now - kill.time < NEW && (near || self.sees(kill.system));
            self.history.kill(kill, counts, now);
        }
        self.history.settle();
        cx.notify();
    }

    /// Some of what came is what an alert asks for.
    fn asked_for(&mut self, asked: &AskedFor, cx: &mut Context<Self>) {
        let (system, time) = match &asked.what {
            Told::Heard(heard) => (heard.sense.moved_to.or(heard.system), heard.report.time),
            Told::Kill(kill) => (Some(kill.system), kill.time),
        };
        let Some(system) = system.filter(|&s| self.is_on_map(s)) else {
            return;
        };
        if let Told::Kill(kill) = &asked.what {
            // Listed however old or far: an alert told of it.
            self.history.kill(kill, true, now());
        }
        (self.history).asked_for(system, time, asked.alerts.clone());
        self.history.settle();
        cx.notify();
    }

    /// Whether a system is in sight in the window, and close enough for
    /// its popup.
    fn sees(&self, system: usize) -> bool {
        let lens = self.lens.borrow();
        let (w, h) = lens.size;
        let camera = lens.camera(&self.chart);
        self.ticking.is_some()
            && w > 0.0
            && canvas::is_close(camera.gap(&self.chart))
            && self.chart.node(system).is_some_and(|node| {
                let at = camera.to_screen(self.chart.nodes[node].at, w, h);
                contains(((0.0, 0.0), (w, h)), at)
            })
    }

    /// Pick a system, and bring it to the middle if it isn't in sight.
    fn look_at(&mut self, system: usize, cx: &mut Context<Self>) {
        if self.sees(system) {
            self.pick(Some(system), cx);
        } else {
            self.show(system, cx);
        }
    }

    /// List what was reported lately, or put the list away.
    fn list(&mut self, on: bool, cx: &mut Context<Self>) {
        self.listing = on;
        cx.notify();
    }

    /// Follow the main if they're somewhere else now.
    fn arrived(&mut self, cx: &mut Context<Self>) {
        let home = self.main(cx).map(|(_, system)| system);
        if home == self.home {
            return;
        }
        let first = self.home.is_none();
        self.home = home;
        if self.follow {
            self.go_home(first);
        }
    }

    /// Show where the main is, on the tab that's open; on their region's
    /// with `region`.
    fn go_home(&mut self, region: bool) {
        let Some(home) = self.home.filter(|&h| self.is_on_map(h)) else {
            return;
        };
        match self.tab {
            Tab::Nearby if !region => {}
            Tab::NewEden if !region => self.lens.borrow_mut().look = Some((home, (0.0, 0.0))),
            _ => {
                let region = self.region_of(home);
                if self.tab == Tab::Region(region) {
                    return;
                }
                let last = self.followed.take();
                if !self.regions.contains(&region) {
                    match self.regions.iter().position(|&r| Some(r) == last) {
                        Some(at) => self.regions[at] = region,
                        None => self.regions.push(region),
                    }
                    self.followed = Some(region);
                }
                self.tab = Tab::Region(region);
            }
        }
    }

    /// Why the main can't be shown: nobody knows where they are, or it's
    /// on no map.
    fn lost(&self, cx: &gpui::App) -> Option<String> {
        match self.main(cx) {
            None => Some(
                "None of your characters is in the game, so there's no location to show.".into(),
            ),
            Some((_, system)) if self.is_on_map(system) => None,
            Some((name, system)) => {
                let system = &self.data.systems[system].name;
                Some(format!("{name} is in {system}, which isn't on the map."))
            }
        }
    }

    /// Bring the main to the middle, or `aside`, so many pixels left and up
    /// of it: on this chart if they're on it, else where following them
    /// would go. It doesn't switch that on.
    fn focus_main(&mut self, aside: (f32, f32), cx: &mut Context<Self>) {
        self.home = self.main(cx).map(|(_, system)| system);
        let Some(home) = self.home.filter(|&h| self.is_on_map(h)) else {
            return;
        };
        if self.chart.node(home).is_none() {
            self.go_home(true);
        }
        self.lens.borrow_mut().look = Some((home, aside));
        self.changed(cx);
    }

    fn set_follow(&mut self, on: bool, cx: &mut Context<Self>) {
        self.follow = on;
        if on {
            self.home = self.main(cx).map(|(_, system)| system);
            self.go_home(true);
        }
        self.changed(cx);
    }

    /// Show a tab, opening a region's. Another region than the main's
    /// stops following.
    fn open(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Tab::Region(region) = tab {
            if !self.regions.contains(&region) {
                self.regions.push(region);
            }
            if self.home.map(|h| self.region_of(h)) != Some(region) {
                self.follow = false;
                // Theirs now, not the one following would replace.
                if self.followed == Some(region) {
                    self.followed = None;
                }
            }
        }
        self.tab = tab;
        self.save_regions(cx);
        self.changed(cx);
    }

    fn close(&mut self, region: u32, cx: &mut Context<Self>) {
        let Some(at) = self.regions.iter().position(|&r| r == region) else {
            return;
        };
        self.regions.remove(at);
        self.followed = self.followed.filter(|&r| r != region);
        if self.tab == Tab::Region(region) {
            // Its neighbour; New Eden when there's none.
            let next = self.regions.get(at).or(self.regions.last());
            self.tab = next.map_or(Tab::NewEden, |&r| Tab::Region(r));
            self.follow = false;
        }
        self.lens.borrow_mut().cameras.remove(&Kind::Region(region));
        self.save_regions(cx);
        self.changed(cx);
    }

    /// The regions opened by hand are there next time.
    fn save_regions(&mut self, cx: &mut Context<Self>) {
        let kept = self.regions.iter().filter(|&&r| Some(r) != self.followed);
        let names: Vec<String> = kept
            .filter_map(|&r| Some(self.data.region(r)?.name.clone()))
            .collect();
        if names != self.settings.regions {
            self.settings.regions = names.clone();
            self.shared.edit(cx, move |c| c.map.regions = names.clone());
        }
    }

    /// Bring a system to the middle and pick it: on the chart that's open
    /// if it's there, else on its region's if that's open, else on New
    /// Eden.
    fn show(&mut self, system: usize, cx: &mut Context<Self>) {
        if !self.is_on_map(system) {
            return;
        }
        if self.chart.node(system).is_none() {
            let region = self.region_of(system);
            self.tab = if self.regions.contains(&region) {
                Tab::Region(region)
            } else {
                Tab::NewEden
            };
            self.follow = false;
        }
        self.pick(Some(system), cx);
        self.lens.borrow_mut().look = Some((system, (0.0, 0.0)));
        self.changed(cx);
    }

    fn pick(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        if self.picked != system {
            // Its popup said as much as the details.
            let before = self.picked;
            self.picked = system;
            self.close_popups(before, cx);
            cx.notify();
        }
    }

    /// Since when a system's intel opens a popup by itself, if it's in
    /// sight and there's room: it's asked for, new, and wasn't closed.
    fn popup_since(&self, system: usize, now: i64) -> Option<i64> {
        let intel = self.intel.get(&system)?;
        if !self.settings.popups || intel.clear {
            return None;
        }
        let since = self.history.opens(system, intel.time)?;
        let closed = self.closed.get(&system).is_some_and(|&at| since <= at);
        (now - since < NEW && !closed).then_some(since)
    }

    fn opens_popup(&self, system: usize, now: i64) -> bool {
        self.popup_since(system, now).is_some()
    }

    /// What each choice of intel is called.
    fn intel_choices(&self) -> [(MapIntel, String); 3] {
        let range = self.history.range();
        let range = range::label(range.near, range.jumps);
        [
            (MapIntel::Alerts, "Only My Alerts".into()),
            (MapIntel::Feed, format!("Same as Intel Feed ({range})")),
            (MapIntel::All, "All Intel".into()),
        ]
    }

    fn intel_chosen(&self) -> String {
        let mut choices = self.intel_choices().into_iter();
        let chosen = choices.find(|(which, _)| *which == self.settings.intel);
        chosen.map_or(String::new(), |(_, label)| label)
    }

    /// Why there can't be any intel with "Only My Alerts", if that's so.
    /// And whether Alerts can help.
    fn no_alerts(&self, cx: &gpui::App) -> Option<(&'static str, bool)> {
        if self.settings.intel != MapIntel::Alerts {
            return None;
        }
        let alerts = &self.shared.config(cx).alerts;
        let intel = |r: &Rule| matches!(r.when, When::Intel(_)) && r.when.problem().is_none();
        if self.shared.status.read(cx).one_window {
            return Some(("Alerts need Dopamisk running", false));
        }
        (!alerts.active().any(intel)).then_some(("No alert for intel is on", true))
    }

    /// Don't open these by themselves again for the same intel.
    fn close_popups(&mut self, systems: impl IntoIterator<Item = usize>, cx: &mut Context<Self>) {
        for system in systems {
            if let Some(intel) = self.intel.get(&system) {
                self.closed.insert(system, intel.time);
            }
        }
        cx.notify();
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.settings.colors = mode.key().into();
        self.shared
            .edit(cx, move |c| c.map.colors = mode.key().into());
        self.changed(cx);
    }

    fn set_ship(&mut self, ship: Ship, cx: &mut Context<Self>) {
        self.ship = ship;
        self.settings.ship = ship.key().into();
        self.shared
            .edit(cx, move |c| c.map.ship = ship.key().into());
        self.changed(cx);
    }

    fn set_calibration(&mut self, level: u8, cx: &mut Context<Self>) {
        self.settings.jump_calibration = level;
        self.shared
            .edit(cx, move |c| c.map.jump_calibration = level);
        self.changed(cx);
    }

    fn set_nearby_jumps(&mut self, jumps: u32, cx: &mut Context<Self>) {
        self.settings.nearby_jumps = jumps;
        self.shared.edit(cx, move |c| c.map.nearby_jumps = jumps);
        self.changed(cx);
    }

    /// What's said of a system in its popup, besides the intel.
    fn head(&self, system: usize, cx: &gpui::App) -> popup::Head {
        let intel = self.shared.intel.read(cx);
        let holders = self.status.holders.as_ref();
        let holder = holders.and_then(|h| self.status.names.get(h.get(&system)?));
        let mine = intel.positions.iter().filter(|(_, at)| *at == system);
        let mine: Vec<&str> = mine.map(|(name, _)| name.as_str()).collect();
        let heard = self.intel.get(&system);
        popup::Head {
            system,
            count: heard.map_or(0, |i| i.count),
            time: heard.map_or(0, |i| i.time),
            clear: heard.is_some_and(|i| i.clear),
            alerts: self.alerts_of(system),
            holder: holder.map(|h| h.clone().into()),
            jumps: intel.jumps.get(&system).copied(),
            mine: (!mine.is_empty()).then(|| {
                let are = if mine.len() == 1 { "is" } else { "are" };
                format!("{} {are}", mine.join(", ")).into()
            }),
        }
    }

    /// The alerts that ask for what's going on in a system.
    fn alerts_of(&self, system: usize) -> Vec<String> {
        let entry = self.history.alerted(system);
        entry.map(|e| e.alerts.clone()).unwrap_or_default()
    }

    /// What the intel's rows are drawn from.
    fn with_look<R>(
        &self,
        t: &Tokens,
        keys: bool,
        cx: &mut gpui::App,
        draw: impl FnOnce(&Look, &mut gpui::App) -> R,
    ) -> R {
        self.shared.pilots.clone().update(cx, |known, cx| {
            let look = Look {
                t,
                now: now(),
                data: self.data,
                known,
                viewer: Viewer::Map,
                tags: self.settings.tags,
                pictures: self.settings.pictures,
                ages: true,
                links: true,
                keys,
            };
            draw(&look, cx)
        })
    }

    /// Switch a part of the popups on or off.
    fn set_option(&mut self, set: fn(&mut MapSettings, bool), on: bool, cx: &mut Context<Self>) {
        set(&mut self.settings, on);
        self.shared.edit(cx, move |c| set(&mut c.map, on));
        cx.notify();
    }

    /// Which sites the Mining colours are about.
    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.settings.sites = filter;
        self.shared.edit(cx, move |c| c.map.sites = filter);
        self.changed(cx);
    }

    fn set_intel(&mut self, which: MapIntel, cx: &mut Context<Self>) {
        self.settings.intel = which;
        self.shared.edit(cx, move |c| c.map.intel = which);
        self.choose_intel(cx);
        cx.notify();
    }

    /// Show the systems around one; None for around the main.
    fn set_around(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        self.around = system;
        self.changed(cx);
    }

    /// Show how far one can jump from a system; None for from the main's.
    fn set_from(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        self.from = system;
        self.changed(cx);
    }

    /// config.toml changed, maybe by hand; or the main is another one.
    fn configured(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shared.config(cx).map.clone();
        if wanted != self.settings {
            self.mode = Mode::from_key(&wanted.colors).unwrap_or(Mode::Security);
            self.ship = Ship::from_key(&wanted.ship).unwrap_or(Ship::Capital);
            // Open tabs stay as they are: they're this window's.
            self.settings = wanted;
            self.changed(cx);
        }
        // The Intel Feed's range may be another.
        if self.choose_intel(cx) {
            cx.notify();
        }
        let home = self.home;
        self.arrived(cx);
        if home != self.home {
            self.changed(cx);
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.work_out();
        cx.notify();
    }

    /// Where Nearby is about, if anywhere.
    fn centre(&self) -> Option<usize> {
        self.around.or(self.home).filter(|&s| self.is_on_map(s))
    }

    /// Make the chart and the colours for what's chosen. Both take well
    /// under a frame.
    fn work_out(&mut self) {
        let jumps = self.settings.nearby_jumps.clamp(1, MOST_JUMPS);
        let kind = match (self.tab, self.centre()) {
            (Tab::Region(region), _) => Kind::Region(region),
            (Tab::Nearby, Some(centre)) => Kind::Nearby { centre, jumps },
            _ => Kind::NewEden,
        };
        if kind != self.chart.kind {
            if let Kind::Nearby { .. } = self.chart.kind {
                self.lens.borrow_mut().cameras.remove(&self.chart.kind);
            }
            self.chart = match kind {
                Kind::NewEden => self.new_eden.clone(),
                _ => Rc::new(Chart::new(self.data, kind)),
            };
        }
        let from = self.from.or(self.home).filter(|&s| self.is_on_map(s));
        self.reach = Rc::new(from.filter(|_| self.mode == Mode::JumpRange).map(|from| {
            let range = self.ship.range(self.settings.jump_calibration);
            (from, jump_range::reach(self.data, from, range))
        }));
        let shown: Vec<usize> = self.chart.nodes.iter().map(|n| n.system).collect();
        self.painted = Rc::new(Painted::new(self.mode, &self.inputs(), &shown));
    }

    fn inputs(&self) -> Inputs<'_> {
        Inputs {
            data: self.data,
            status: &self.status,
            intel: &self.intel,
            reach: self
                .reach
                .as_ref()
                .as_ref()
                .map(|(from, reach)| (*from, reach)),
            sites: &self.sites,
            filter: self.settings.sites,
        }
    }

    /// Ask EVE what happened in the last hour, if it's time to.
    fn ask_status(&mut self, cx: &mut Context<Self>) {
        if !self.timer.start(Instant::now()) {
            return;
        }
        let (data, last) = (self.data, (*self.status).clone());
        let asked = cx.background_spawn(async move { Status::ask(Api::shared(), data, last) });
        cx.spawn(async move |this, cx| {
            let status = asked.await;
            let _ = this.update(cx, |map, cx| {
                map.timer.done(status.is_complete());
                map.status = Rc::new(status);
                map.changed(cx);
            });
        })
        .detach();
    }

    /// Whether what's coloured by isn't known yet.
    fn is_waiting(&self) -> bool {
        self.mode.needs_status() && self.painted.legend.is_empty()
    }
}

/// The most jumps around a system: a row past it would be too long to
/// read.
const MOST_JUMPS: u32 = 10;
