//! The map: all of New Eden, a region to a tab, or the systems near one,
//! with the characters, the intel, and systems coloured by what's asked
//! of them. What it works out is in `crate::map`; here are its state
//! (this file), its window (`view`), the drawing (`canvas`), the popups
//! over it (`popup`) and the ships that turn around systems (`ships`).
//! The systems with intel are listed over it by the Intel window's view,
//! under a button that can be moved anywhere on the map.
//!
//! It follows a character: the main, the configured one or the first
//! that's logged in; the one flown, in the EVE client that had the focus
//! last; or one by name. The region's tab goes where they go, until
//! another region is opened by hand, and the map keeps them in view. Other windows show a system on it with
//! `panel_bridge::request(UiRequest::ShowOnMap(Some(id)))`.

mod canvas;
mod eyes;
mod own;
mod plates;
mod popup;
mod regions;
mod ships;
mod view;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, App, Context, Entity, Task, Window};
use gpui_kit_assets::IconName;

pub(super) use self::view::menu::{
    of_system as system_menu, of_system_unasked as system_menu_unasked,
};

use self::own::Own;
use super::intel_window::IntelWindow;
use super::{Screen, Shared};
use crate::assets::load::{self, Disk, Esi, Prices};
use crate::config::{FeedAt, Following, IntelKind, MapSettings};
use crate::eve_api::Api;
use crate::eve_data::{self, universe::Universe};
use crate::eve_focus;
use crate::intel::kills::Kill;
use crate::intel::own_local::{Here, Heres};
use crate::intel::positions::now;
use crate::intel::source::Source;
use crate::intel::state::{with_own, with_sights, Known, Said};
use crate::intel::watched::Sights;
use crate::intel::wormholes::Wormhole;
use crate::map::about::About;
use crate::map::bridges::{Line, Lines};
use crate::map::chart::{Camera, Chart, Kind};
use crate::map::colors::{timer_says, Contested, Inputs, Inside, Mode, Painted};
use crate::map::intel::{self, Layer};
use crate::map::jump_range::{self, Ship};
use crate::map::mining::Sites;
use crate::map::popup::{contains, left, Area};
use crate::map::regions::{Flight, Regions};
use crate::map::rows::{Asked, Rows, Seen, Slide, Space, View, MOST_ROWS};
use crate::map::status::{Status, Timer};
use crate::map::watch::{eyes, sees_hostiles, Eye, Eyes};
use crate::mining::price::Priced;
use crate::mining::settings::Filter;
use crate::panel::history::{Arrival, Place};
use crate::panel::intel::News;
use crate::panel::kit::icons;
use crate::panel::motion;
use crate::panel::pilots::Viewer;
use crate::panel::places;
use crate::panel::screens::intel_card::Look;
use crate::panel::timers::Viewer as Needed;
use crate::panel::tokens::Tokens;
use crate::panel_bridge::UiRequest;
use crate::sovereignty::timer::Timer as Contest;
use crate::structures::kinds;

/// How often the ages of the intel move on, and EVE may be asked again.
const TICK: Duration = Duration::from_secs(5);
/// How long someone is in a system before its structures are looked up.
const STAYS: Duration = Duration::from_secs(20);
/// Seconds before EVE is asked for prices again if it didn't answer.
const PRICES_AGAIN: i64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    NewEden,
    /// New Eden as its regions.
    Regions,
    Nearby,
    /// By its ID.
    Region(u32),
}

/// The first three in the config, where a region is its name.
const NEW_EDEN: &str = "new-eden";
const REGIONS: &str = "regions";
const NEARBY: &str = "nearby";

impl Tab {
    /// `region`: the one so called, if there is one.
    fn from_key(key: &str, region: Option<u32>) -> Tab {
        match (key, region) {
            (REGIONS, _) => Tab::Regions,
            (NEARBY, _) => Tab::Nearby,
            (_, Some(region)) => Tab::Region(region),
            _ => Tab::NewEden,
        }
    }
}

/// How the map is left, as the config has it.
#[derive(Clone)]
struct LeftAs {
    tab: Option<String>,
    follow: bool,
    around: Option<String>,
    from: Option<String>,
    feed_open: bool,
}

impl LeftAs {
    /// Write what isn't as `before`, and nothing else.
    fn put_changes(&self, before: &LeftAs, to: &mut MapSettings) {
        if self.tab != before.tab {
            to.tab = self.tab.clone();
        }
        // One goes with the other.
        if (self.follow, &self.around) != (before.follow, &before.around) {
            to.follow = self.follow;
            to.around = self.around.clone();
        }
        if self.from != before.from {
            to.from = self.from.clone();
        }
        if self.feed_open != before.feed_open {
            to.feed_open = self.feed_open;
        }
    }
}

/// Where one is on the map.
#[derive(Debug, Clone, Copy)]
struct At {
    tab: Tab,
    /// What Nearby is about, if it was chosen.
    around: Option<usize>,
    picked: Option<usize>,
    /// As it was when one left: another of these is no other place.
    follow: bool,
    /// Where the map looked, and at which chart.
    camera: Option<(Kind, Camera)>,
}

impl At {
    /// Whether Nearby still has the chart it had here, seen on `tab` with
    /// `kind`; `home`: where whoever is followed is.
    fn is_still_shown(&self, tab: Tab, kind: Kind, home: Option<usize>) -> bool {
        let (Kind::Nearby { centre, .. } | Kind::Rows { centre, .. }) = kind else {
            return false;
        };
        self.tab == tab && Some(centre) == self.around.or(home)
    }

    /// Whether what Nearby is about may be another here than on `tab`, with
    /// the system `chosen` there. Only Nearby says which one it is.
    fn is_about_another(&self, tab: Tab, chosen: Option<usize>) -> bool {
        self.tab != tab || (tab == Tab::Nearby && self.around != chosen)
    }
}

impl PartialEq for At {
    fn eq(&self, other: &Self) -> bool {
        let of = |at: &At| (at.tab, at.around, at.picked);
        of(self) == of(other)
    }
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
    /// Whether the map moves if the card of the system picked has no room:
    /// it does once it's picked, and not back at a place as it was.
    settle: Option<bool>,
    origin: (f32, f32),
    size: (f32, f32),
    names: canvas::Names,
    /// What following asks of it.
    keep: view::follow::Keep,
    /// The way from the regions or to them, and when it began.
    flight: Option<(Flight, Instant)>,
    /// Where the region flown out of was: the chart is New Eden's by then.
    left_at: Option<Camera>,
}

impl Lens {
    fn camera(&self, chart: &Chart) -> Camera {
        let fit = || Camera::fit(chart, self.size.0, self.size.1);
        let camera = self.cameras.get(&chart.kind).copied();
        camera.unwrap_or_else(fit).held(chart)
    }

    /// The same once Nearby's rows are where they glide to: cards have their
    /// places by that, and go along.
    fn settled(&self, chart: &Chart) -> Camera {
        let glides = matches!(chart.kind, Kind::Rows { .. });
        let to = self.keep.goes_to(chart.kind).filter(|_| glides);
        to.map_or_else(|| self.camera(chart), |to| to.held(chart))
    }

    /// Move there from `chart`, the one shown until now; if it's back on the
    /// way it's on, from where it is.
    fn fly(&mut self, flight: Flight, chart: &Chart) {
        let leaves = flight.back && chart.kind == Kind::Region(flight.into);
        self.left_at = leaves.then(|| self.camera(chart));
        let now = Instant::now();
        let gone = match self.flight {
            Some((last, start)) if last.into == flight.into && last.back != flight.back => {
                last.turned(now - start)
            }
            _ => Duration::ZERO,
        };
        self.flight = now.checked_sub(gone).map(|start| (flight, start));
    }

    /// Bring the system asked for to the middle, once it's known how big
    /// the window is: in `rows`, where it slides to.
    fn go(&mut self, chart: &Chart, rows: Option<&Rows>) {
        if self.size.0 <= 0.0 {
            return;
        }
        let there = |(system, aside)| {
            let at = chart.nodes[chart.node(system)?].at;
            Some((rows.and_then(|r| r.place_of(system)).unwrap_or(at), aside))
        };
        if let Some((at, aside)) = self.look.take().and_then(there) {
            self.keep.stop();
            let close = self.camera(chart).close_to(at, chart);
            self.cameras.insert(chart.kind, close.aside(aside));
        }
    }

    /// Back at a chart as it was left: another one, such as the rows of a
    /// place that's as in the game now, fits the window.
    fn back_to(&mut self, chart: Kind, left: Option<(Kind, Camera)>) {
        match left.filter(|(kind, _)| *kind == chart) {
            Some((_, camera)) => self.cameras.insert(chart, camera),
            None => self.cameras.remove(&chart),
        };
    }
}

/// The system the rows are about now, if they were about another one and are
/// as many: then they're as close as they were.
fn zoom_stays(before: Kind, now: Kind) -> Option<usize> {
    match (before, now) {
        (
            Kind::Rows { jumps, .. },
            Kind::Rows {
                centre,
                jumps: many,
            },
        ) => (jumps == many).then_some(centre),
        _ => None,
    }
}

/// Where jumps are shown from, and how far each system in range is.
type Reach = Option<(usize, HashMap<usize, f32>)>;

pub struct Map {
    shared: Shared,
    data: &'static Universe,
    settings: MapSettings,
    mode: Mode,
    before: Before,
    /// A card had the map show the timers: their list, which would push that
    /// card away, stays shut until it's asked for.
    list_waits: bool,
    ship: Ship,
    tab: Tab,
    /// The tab drawn last.
    drawn: Tab,
    all_regions: Arc<Regions>,
    /// The tabs after the fixed ones.
    regions: Vec<u32>,
    /// The region's tab that following opened: it goes when they leave.
    followed: Option<u32>,
    /// Whom or what Nearby is about, and so whether the map follows.
    about: About,
    /// The character flown last, as the preview managers tell it.
    flying: Option<String>,
    /// The jumps from the system of the one chosen beside Follow.
    jumps_from: RefCell<Option<(usize, HashMap<usize, u32>)>>,
    _flown: Task<()>,
    /// How often following opened another tab by itself.
    led: usize,
    /// The system jumps start from: where the main is unless one was typed.
    from: Option<usize>,
    picked: Option<usize>,
    /// Where the main was when last looked at.
    home: Option<usize>,
    /// Whether that was ever known: until then the map is starting.
    located: bool,
    chart: Rc<Chart>,
    /// The last chart of Nearby, and where it was moved to, if it was.
    nearby: Option<(Kind, Camera)>,
    /// Nearby's systems a row per jump, while that's what's shown, the room
    /// they have, and their way there from where they were.
    rows: Option<Rc<Rows>>,
    space: Space,
    slide: Option<Slide>,
    seen: Rc<Seen>,
    /// Where my characters are.
    mine: Vec<usize>,
    /// The lines of the Ansiblexes, and which chart they're on.
    bridges: Rc<Lines>,
    bridges_on: Option<Rc<Chart>>,
    /// Kept: it takes longest to make.
    new_eden: Rc<Chart>,
    reach: Rc<Reach>,
    /// Sites to mine.
    sites: Rc<Sites>,
    /// What ore is worth, and when to ask EVE again, in Unix time; none while
    /// it's being asked.
    prices: Arc<Prices>,
    prices_next: Option<i64>,
    painted: Rc<Painted>,
    /// What was reported, and who is in Local where somebody watches.
    reported: Rc<Known>,
    said: Rc<Said>,
    sights: Rc<Sights>,
    /// Who's in Local with the player's own characters.
    local: Rc<Heres>,
    /// The two together.
    known: Rc<Known>,
    intel: Rc<Layer>,
    eyes: Rc<Eyes>,
    /// Only of what was reported: popups open by themselves for that. A
    /// system that's watched is read again and again.
    news: Rc<Layer>,
    /// The icons by the systems, of what my characters have there, and how
    /// many there are of each.
    own: Rc<HashMap<usize, Vec<(Own, usize)>>>,
    /// The window is open.
    shown: bool,
    /// The systems whose popup was closed, and when what it said then was
    /// reported: it opens by itself again for what's newer.
    closed: HashMap<usize, i64>,
    /// Where those reported turned out to be friends, and when they were:
    /// the popup that opened for it stays its time, and says so.
    turned: HashMap<usize, i64>,
    /// Whether the intel is listed over it.
    listing: bool,
    list: Entity<IntelWindow>,
    status: Rc<Status>,
    /// The sovereignty timers while they're shown, and who defends, by ID.
    timers: Rc<Vec<Contest>>,
    defenders: Rc<HashMap<u64, String>>,
    timer: Timer,
    lens: Rc<RefCell<Lens>>,
    /// While the window is open.
    ticking: Option<Task<()>>,
    /// Nothing moves: the desktop asks for less motion, or hasn't said
    /// yet. It's asked while the window is open.
    still: bool,
    watching: Option<Task<()>>,
    /// Until the structures where they are get looked up.
    staying: Option<Task<()>>,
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
        let system = |name: &Option<String>| {
            let name = name.as_ref()?;
            data.systems.iter().position(|s| s.name == *name)
        };
        let mut regions: Vec<u32> = settings.regions.iter().filter_map(id).collect();
        let tab = settings.tab.as_ref();
        let tab = tab.map_or(Tab::NewEden, |tab| Tab::from_key(tab, id(tab)));
        // One that following had opened.
        let followed = match tab {
            Tab::Region(region) if !regions.contains(&region) => {
                regions.push(region);
                Some(region)
            }
            _ => None,
        };
        let new_eden = Rc::new(Chart::new(data, Kind::NewEden));
        let list = cx.new(|_| IntelWindow::for_map(shared));
        let subs = vec![
            cx.observe(&shared.intel, |map, _, cx| map.heard(cx)),
            cx.subscribe(&shared.intel, |map, _, news: &News, cx| map.came(news, cx)),
            cx.observe(&shared.happened, |_, _, cx| cx.notify()),
            // Who of mine is held, on the card.
            cx.observe(&shared.tackled, |_, _, cx| cx.notify()),
            cx.observe(&shared.store, |map, _, cx| map.configured(cx)),
            cx.observe(&shared.mining, |map, mining, cx| {
                let sites = mining.read(cx).sites.clone();
                if !Rc::ptr_eq(&sites, &map.sites) {
                    map.sites = sites;
                    map.changed(cx);
                }
            }),
            cx.observe(&shared.sources, |map, sources, cx| {
                let (sights, own) = (
                    sources.read(cx).sights.clone(),
                    sources.read(cx).own.clone(),
                );
                if !Rc::ptr_eq(&sights, &map.sights) || !Rc::ptr_eq(&own, &map.local) {
                    (map.sights, map.local) = (sights, own);
                    map.lay(cx);
                    map.changed(cx);
                }
            }),
            // Who turned out to be a friend.
            cx.observe(&shared.standings, |map, _, cx| {
                map.lay(cx);
                map.changed(cx);
            }),
            cx.observe(&shared.places, |map, _, cx| {
                map.lay_own(cx);
                cx.notify();
            }),
            // The Ansiblexes, which are lines.
            cx.observe(&shared.structures, |map, _, cx| {
                map.lay_bridges(cx);
                cx.notify();
            }),
            cx.observe(&shared.timers, |map, _, cx| {
                if map.wants_timers() {
                    map.changed(cx);
                }
            }),
            // More about the pilots shown.
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
        ];
        let mut flown = eve_focus::listen();
        let flown = cx.spawn(async move |map, cx| {
            use futures::StreamExt as _;
            while let Some(name) = flown.next().await {
                if map.update(cx, |map, cx| map.flown(name, cx)).is_err() {
                    break;
                }
            }
        });
        let mut map = Map {
            shared: shared.clone(),
            data,
            mode: mode_of(&settings),
            before: Before::default(),
            list_waits: false,
            ship: Ship::from_key(&settings.ship).unwrap_or(Ship::Capital),
            tab,
            drawn: tab,
            all_regions: Arc::new(Regions::new(data, &new_eden)),
            regions,
            followed,
            about: About::new(settings.follow, system(&settings.around)),
            flying: eve_focus::last(),
            jumps_from: RefCell::default(),
            _flown: flown,
            led: 0,
            from: system(&settings.from),
            picked: None,
            home: None,
            located: false,
            chart: new_eden.clone(),
            nearby: None,
            rows: None,
            space: Space::default(),
            slide: None,
            seen: Rc::default(),
            mine: Vec::new(),
            bridges: Rc::default(),
            bridges_on: None,
            new_eden,
            reach: Rc::default(),
            sites: shared.mining.read(cx).sites.clone(),
            prices: Arc::default(),
            prices_next: Some(0),
            painted: Rc::default(),
            reported: Rc::default(),
            said: Rc::default(),
            sights: Rc::default(),
            local: Rc::default(),
            known: Rc::default(),
            intel: Rc::default(),
            eyes: Rc::default(),
            news: Rc::default(),
            own: Rc::default(),
            shown: false,
            closed: HashMap::new(),
            turned: HashMap::new(),
            listing: settings.feed_open,
            list,
            settings,
            status: Rc::default(),
            timers: Rc::default(),
            defenders: Rc::default(),
            timer: Timer::default(),
            lens: Rc::default(),
            ticking: None,
            still: true,
            watching: None,
            staying: None,
            _subs: subs,
        };
        map.work_out();
        map.lay_bridges(cx);
        map.lay_own(cx);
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

    fn place(&self, _: &gpui::App) -> Place {
        let at = At {
            tab: self.tab,
            around: self.about.chosen().filter(|_| self.tab == Tab::Nearby),
            picked: self.picked,
            follow: self.about.follows(),
            camera: None,
        };
        Place::new(at).led(self.led)
    }

    fn left(&self, last: &Place, _: &gpui::App) -> Place {
        let Some(at) = last.get::<At>() else {
            return last.clone();
        };
        let kind = match at.tab {
            Tab::Nearby => self.chart.kind,
            tab => self.kind(tab),
        };
        let gone = at.tab == Tab::Nearby && !at.is_still_shown(self.tab, kind, self.home);
        let camera = match gone {
            true => self.nearby,
            // It has none: that's New Eden's.
            false if at.tab == Tab::Regions => None,
            false => {
                let lens = self.lens.borrow();
                lens.cameras.get(&kind).map(|camera| (kind, *camera))
            }
        };
        let at = At { camera, ..*at };
        Place::new(at).led(self.led)
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        let Some(at) = to.get::<At>() else {
            return Arrival::Gone;
        };
        if !self.tabs().contains(&at.tab) {
            return Arrival::Gone;
        }
        self.by_hand(cx, |map, cx| {
            let follows = map.about.follows();
            if at.is_about_another(map.tab, map.about.chosen()) {
                map.about.back(at.follow, at.around);
            }
            if map.about.follows() != follows {
                map.set_home(map.main(cx).map(|(_, system)| system), cx);
            }
            // Not to a region that my main has left.
            let home = map.home.map(|h| Tab::Region(map.region_of(h)));
            if at.tab != map.tab && matches!(at.tab, Tab::Region(_)) && home != Some(at.tab) {
                map.stay();
            }
            map.tab = at.tab;
        });
        self.pick(at.picked, cx);
        self.work_out();
        let mut lens = self.lens.borrow_mut();
        (lens.look, lens.settle) = (None, Some(false));
        lens.back_to(self.chart.kind, at.camera);
        if self.rows.is_some() {
            // As it was, not where they are now.
            lens.keep.drop_wanted();
        }
        drop(lens);
        self.changed(cx);
        Arrival::There
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.shown = visible;
        self.lay_own(cx);
        self.ticking = visible.then(|| {
            cx.spawn(async move |this, cx| {
                let mut minute = 0;
                loop {
                    cx.background_executor().timer(TICK).await;
                    let there = this.update(cx, |map, cx| {
                        map.ask_status(cx);
                        map.ask_prices(cx);
                        map.look_for_bridges(cx);
                        // When sites are back is said in minutes.
                        let sites = map.mode == Mode::Mining && !map.sites.is_empty();
                        let next = now() / 60 != std::mem::replace(&mut minute, now() / 60);
                        if next && !map.timers.is_empty() {
                            map.changed(cx);
                        }
                        let holes = map.shared.intel.read(cx).wormholes_there().next().is_some();
                        let ages = !map.intel.is_empty() || !map.eyes.is_empty();
                        if ages || ((sites || holes) && next) {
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
            self.ask_prices(cx);
            self.look_for_bridges(cx);
            self.shared.logins.update(cx, |l, cx| l.look(cx));
            (self.shared.waypoints).update(cx, |w, cx| w.look(cx).detach());
        } else {
            // Shown again, it's where they are at once.
            let mut lens = self.lens.borrow_mut();
            lens.keep.hidden();
            lens.flight = None;
        }
        self.look_ahead(cx);
        self.look_at_timers(cx);
        self.shared.pilots.update(cx, |known, cx| match visible {
            true => known.open(Viewer::Map, cx),
            false => known.close(Viewer::Map),
        });
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        let UiRequest::ShowOnMap(at) = request else {
            return;
        };
        if at.is_some() && !self.located {
            // `dopamisk map NAME`: where the main is comes out later, and
            // mustn't take its place.
            self.stay();
        }
        match at {
            // As it was left.
            None => {}
            Some(id) if self.data.region(*id).is_some() => self.turn_to(Tab::Region(*id), cx),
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

/// The one `following` names, unless it's the main: whoever is flown is the
/// main until one is.
fn by_name<'a>(following: &'a Following, flying: Option<&'a str>) -> Option<&'a str> {
    match following {
        Following::Main => None,
        Following::Flying => flying,
        Following::Character(name) => Some(name),
    }
}

/// The one of that name, if it's known where they are; without a name the
/// main, or the first there is.
fn locate<'a>(
    name: Option<&str>,
    main: Option<&str>,
    positions: &'a [(String, usize)],
) -> Option<&'a (String, usize)> {
    let of = |who: &str| positions.iter().find(|(name, _)| name == who);
    match name {
        Some(name) => of(name),
        None => main.and_then(of).or_else(|| positions.first()),
    }
}

/// The character distances start at, if they're in the game: of that name,
/// or the main. Else they start at the nearest.
fn starts<'a>(
    name: Option<&str>,
    main: Option<&str>,
    positions: &'a [(String, usize)],
) -> Option<&'a (String, usize)> {
    let who = name.or(main)?;
    positions.iter().find(|(name, _)| name == who)
}

/// How far a system is from one of the player's characters.
struct Away {
    who: String,
    /// The system they're in.
    at: usize,
    /// None: no gates lead there.
    jumps: Option<u32>,
}

impl Away {
    /// "7 jumps from Ana Prime in HED-GP".
    fn says(&self, data: &Universe) -> Option<String> {
        let (n, at) = (self.jumps?, &data.systems[self.at].name);
        let s = if n == 1 { "" } else { "s" };
        Some(format!("{n} jump{s} from {} in {at}", self.who))
    }
}

impl Map {
    /// How far a system is from the character chosen beside Follow, whether
    /// that's on or not; from the nearest if that one isn't in the game.
    fn away(&self, system: usize, cx: &gpui::App) -> Option<Away> {
        let intel = self.shared.intel.read(cx);
        let main = self.shared.config(cx).main_character.as_deref();
        let Some((who, at)) = starts(self.whom(), main, &intel.positions) else {
            let (who, at) = intel.nearest(system)?;
            return Some(Away {
                who: who.to_string(),
                at,
                jumps: intel.jumps.get(&system).copied(),
            });
        };
        let mut from = self.jumps_from.borrow_mut();
        if from.as_ref().is_none_or(|(of, _)| of != at) {
            *from = Some((*at, self.data.jumps([*at], u32::MAX)));
        }
        let jumps = from.as_ref().and_then(|(_, all)| all.get(&system).copied());
        Some(Away {
            who: who.clone(),
            at: *at,
            jumps,
        })
    }

    /// The character followed, and the system they're in: the main
    /// unless following another, who may not be in the game.
    fn main(&self, cx: &gpui::App) -> Option<(String, usize)> {
        self.locate(self.chosen(), cx)
    }

    /// The character chosen beside Follow, whether that's on or not, and
    /// where they are: whom Focus Current Location shows.
    fn current(&self, cx: &gpui::App) -> Option<(String, usize)> {
        self.locate(self.whom(), cx)
    }

    /// Where the one of that name is, or the main.
    fn locate(&self, name: Option<&str>, cx: &gpui::App) -> Option<(String, usize)> {
        let main = self.shared.config(cx).main_character.as_deref();
        locate(name, main, &self.shared.intel.read(cx).positions).cloned()
    }

    /// The character followed by name, while it isn't the main.
    fn chosen(&self) -> Option<&str> {
        self.whom().filter(|_| self.about.follows())
    }

    /// The one chosen beside Follow, unless it's the main, as it is where
    /// nothing tells who is flown.
    fn whom(&self) -> Option<&str> {
        let flying = self.flying.as_deref().filter(|_| eve_focus::is_told());
        by_name(&self.settings.following, flying)
    }

    /// The player switched to another EVE client.
    fn flown(&mut self, name: String, cx: &mut Context<Self>) {
        let other = self.flying.as_ref() != Some(&name);
        self.flying = Some(name);
        if self.about.follows() && self.settings.following == Following::Flying {
            let home = self.home;
            if other && self.main(cx).is_none() {
                // Not where the one before them is.
                self.set_home(None, cx);
            }
            self.arrived(cx);
            if home != self.home {
                self.changed(cx);
            }
        }
        if self.settings.following == Following::Flying {
            // Its name, in the options, the fields and the tooltip.
            cx.notify();
        }
    }

    fn region_of(&self, system: usize) -> u32 {
        self.data.systems[system].region
    }

    fn is_on_map(&self, system: usize) -> bool {
        self.data.systems[system].map.is_some()
    }

    fn tabs(&self) -> Vec<Tab> {
        let regions = self.regions.iter().copied().map(Tab::Region);
        [Tab::NewEden, Tab::Regions, Tab::Nearby]
            .into_iter()
            .chain(regions)
            .collect()
    }

    /// Something was heard, or a character moved.
    fn heard(&mut self, cx: &mut Context<Self>) {
        let intel = self.shared.intel.read(cx);
        self.mine = intel.positions.iter().map(|(_, system)| *system).collect();
        let (known, said) = (intel.known.clone(), intel.said.clone());
        if !Rc::ptr_eq(&known, &self.reported) || !Rc::ptr_eq(&said, &self.said) {
            (self.reported, self.said) = (known, said);
            self.lay(cx);
            let news = &self.news;
            (self.closed).retain(|system, _| news.contains_key(system));
        }
        self.arrived(cx);
        self.changed(cx);
    }

    /// What's known, for the chart, by who's a friend now.
    fn lay(&mut self, cx: &mut Context<Self>) {
        let who = self.shared.standings.read(cx).known();
        let layer = |known: &Known| intel::layer(known, self.data, eve_data::types(), &who);
        // Those in Local are news when they come, not each time it's read.
        let news = match self.local.is_empty() {
            true => layer(&self.reported),
            false => {
                let came = |here: &Here| here.came;
                layer(&with_own(
                    &self.reported,
                    &self.local,
                    &self.sights,
                    &who,
                    came,
                ))
            }
        };
        let news = Rc::new(news);
        self.turned
            .retain(|system, at| news.get(system).is_some_and(|i| i.time == *at));
        for (&system, now) in news.iter().filter(|(_, i)| i.only_friends) {
            let before = self.news.get(&system);
            if before.is_some_and(|b| b.time == now.time && !b.only_friends) {
                self.turned.insert(system, now.time);
            }
        }
        if self.sights.is_empty() && self.local.is_empty() {
            self.known = self.reported.clone();
            self.intel = news.clone();
        } else {
            let known = with_sights(&self.reported, &self.sights, &self.said);
            let read = |here: &Here| here.read;
            self.known = Rc::new(with_own(&known, &self.local, &self.sights, &who, read));
            self.intel = Rc::new(layer(&self.known));
        }
        self.eyes = Rc::new(eyes(&self.sights, &self.local, &who, &self.intel));
        self.news = news;
    }

    /// Kills in sight are listed, however far from my characters.
    fn came(&mut self, news: &News, cx: &mut Context<Self>) {
        let now = now();
        let within = intel::kills_begin_within(&self.settings);
        let seen =
            |k: &&Kill| now - k.time < within && self.is_on_map(k.system) && self.sees(k.system);
        let seen: Vec<&Kill> = news.kills.iter().filter(seen).collect();
        if !seen.is_empty() {
            self.shared.happened.clone().update(cx, |happened, cx| {
                seen.iter().for_each(|kill| happened.in_sight(kill, cx));
            });
        }
    }

    /// Whether a system is in sight in the window, and close enough for
    /// its popup.
    fn sees(&self, system: usize) -> bool {
        let lens = self.lens.borrow();
        let (w, h) = lens.size;
        let camera = lens.camera(&self.chart);
        self.ticking.is_some()
            && !self.shows_regions()
            && w > 0.0
            && canvas::is_close(camera.gap(&self.chart))
            && self.chart.node(system).is_some_and(|node| {
                let at = camera.to_screen(self.chart.nodes[node].at, w, h);
                contains(((0.0, 0.0), (w, h)), at)
            })
    }

    /// Whether New Eden's regions are what's shown.
    fn shows_regions(&self) -> bool {
        self.tab == Tab::Regions
    }

    /// Whether all there is fits the window as it is: there's nothing to
    /// move.
    fn stays_put(&self) -> bool {
        let fits = || self.lens.borrow().camera(&self.chart).scale <= 1.0;
        self.shows_regions() || (self.rows.is_some() && fits())
    }

    /// The gates of the shortest ways to a system in Nearby's rows, from
    /// their nearer end, as far as they're shown.
    fn way(&self, to: usize) -> Vec<(usize, usize)> {
        let shown = |s: usize| self.chart.node(s).is_some();
        let rows = self.rows.as_ref().filter(|_| shown(to));
        let way = rows.map_or(Vec::new(), |rows| rows.way(self.data, to));
        let seen = way.into_iter();
        seen.filter(|&(from, to)| shown(from) && shown(to))
            .collect()
    }

    /// Where a system is on the chart, or goes if it's on its way there: a
    /// card has its place by that, and slides along.
    fn goes_to(&self, system: usize) -> Option<(f32, f32)> {
        match (&self.rows, &self.slide) {
            (Some(rows), Some(_)) => rows.place_of(system),
            _ => Some(self.chart.nodes[self.chart.node(system)?].at),
        }
    }

    /// How far a system still is from there, in pixels.
    fn off_place(&self, system: usize) -> (f32, f32) {
        let lens = self.lens.borrow();
        let (camera, settled) = (lens.camera(&self.chart), lens.settled(&self.chart));
        let node = self.chart.node(system);
        let node = node.filter(|_| self.slide.is_some() || camera != settled);
        let at = node.map(|n| self.chart.nodes[n].at);
        let off = at.zip(self.goes_to(system));
        off.map_or((0.0, 0.0), |(at, to)| {
            let (w, h) = lens.size;
            let (at, to) = (camera.to_screen(at, w, h), settled.to_screen(to, w, h));
            (at.0 - to.0, at.1 - to.1)
        })
    }

    /// Where a system's card is, for its place by where the system goes.
    fn along(&self, system: usize, ((a, b), (c, d)): Area) -> Area {
        let (x, y) = self.off_place(system);
        ((a + x, b + y), (c + x, d + y))
    }

    /// Places all along the ways to these, for cards to keep off them, and
    /// what says how many a row leaves out.
    fn way_places(&self, to: impl Iterator<Item = usize>) -> Vec<(f32, f32)> {
        const PIECES: u8 = 4;
        let place = |s: usize| self.goes_to(s);
        let rest = self
            .rows
            .iter()
            .flat_map(|rows| rows.rest.iter().map(|r| r.at));
        let gates = to.flat_map(|to| self.way(to));
        let ends = gates.filter_map(|(from, to)| Some((place(from)?, place(to)?)));
        let along = |((ax, ay), (bx, by)): ((f32, f32), (f32, f32))| {
            let part = move |i: u8| f32::from(i) / f32::from(PIECES);
            let at = move |part: f32| (ax + (bx - ax) * part, ay + (by - ay) * part);
            (0..PIECES).map(move |i| at(part(i)))
        };
        ends.flat_map(along).chain(rest).collect()
    }

    /// Whether a system is on the chart, or left out of one of its rows: it
    /// takes another's place there once it's picked.
    fn is_on_chart(&self, system: usize) -> bool {
        let in_rows = || self.rows.as_ref().is_some_and(|rows| rows.has(system));
        self.chart.node(system).is_some() || in_rows()
    }

    /// Whether the chart's systems aren't where its camera has them: its
    /// regions are shown, or it's on the way.
    fn is_away(&self) -> bool {
        self.shows_regions() || self.lens.borrow().flight.is_some()
    }

    /// Fly from the regions into the one that's open now, or back.
    fn take_off(&mut self) {
        let before = std::mem::replace(&mut self.drawn, self.tab);
        if before == self.tab {
            return;
        }
        let (into, back) = match (before, self.tab) {
            (Tab::Regions, Tab::Region(id)) => (Some(id), false),
            (Tab::Region(id), Tab::Regions) => (Some(id), true),
            _ => (None, false),
        };
        // Unless nobody sees it, or wants it to move.
        let into = into.filter(|&id| self.shown && !self.still && self.all_regions.has(id));
        let mut lens = self.lens.borrow_mut();
        match into {
            // Before the chart is another one.
            Some(into) => lens.fly(Flight { into, back }, &self.chart),
            None => lens.flight = None,
        }
    }

    /// Pick a system, and bring it to the middle if it isn't in sight.
    fn look_at(&mut self, system: usize, cx: &mut Context<Self>) {
        if self.sees(system) {
            self.pick(Some(system), cx);
        } else {
            self.find(system, cx);
        }
    }

    /// [`Self::show`] a system the player chose here.
    fn find(&mut self, system: usize, cx: &mut Context<Self>) {
        self.by_hand(cx, |map, cx| map.show(system, cx));
    }

    /// List the intel, or put the list away.
    fn list(&mut self, on: bool, cx: &mut Context<Self>) {
        self.by_hand(cx, |map, _| map.listing = on);
        cx.notify();
    }

    /// Follow the main if they're somewhere else now.
    fn arrived(&mut self, cx: &mut Context<Self>) {
        let home = self.main(cx).map(|(_, system)| system);
        // One who's gone is where they were last.
        let home = home.or(self.home.filter(|_| self.chosen().is_some()));
        if home == self.home {
            return;
        }
        let first = !self.located;
        self.set_home(home, cx);
        if self.about.follows() {
            let before = self.tab;
            // Unless it's as they left it.
            self.go_home(first && self.settings.tab.is_none());
            if self.tab != before {
                self.led += 1;
            }
            self.keep_home();
        }
    }

    fn set_home(&mut self, home: Option<usize>, cx: &mut Context<Self>) {
        self.about.known(home.filter(|&h| self.is_on_map(h)));
        self.located |= home.is_some();
        if home != self.home {
            self.home = home;
            self.look_ahead(cx);
        }
    }

    /// Stop following: Nearby stays about where they are now.
    fn stay(&mut self) {
        self.about.stay(self.home.filter(|&h| self.is_on_map(h)));
    }

    /// Have the menu of the system they're in ready, once they stay there:
    /// EVE isn't asked about each one they fly through.
    fn look_ahead(&mut self, cx: &mut Context<Self>) {
        self.staying = self.home.filter(|_| self.shown).map(|home| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STAYS).await;
                let _ = this.update(cx, |map, cx| {
                    (map.shared.structures).update(cx, |s, cx| s.look(home, cx));
                });
            })
        });
    }

    /// Have the Ansiblexes while they're shown: EVE is asked once an hour.
    fn look_for_bridges(&mut self, cx: &mut Context<Self>) {
        if self.shown && self.settings.ansiblex_routes {
            (self.shared.structures).update(cx, |s, cx| s.look_for_bridges(cx));
        }
    }

    /// Their lines on the chart, again if it or they changed.
    fn lay_bridges(&mut self, cx: &App) {
        let links = match self.settings.ansiblex_routes {
            true => self.shared.structures.read(cx).bridges().links,
            false => Rc::default(),
        };
        let on = self.bridges_on.as_ref();
        let same = on.is_some_and(|on| Rc::ptr_eq(on, &self.chart));
        if !same || self.bridges.links != *links {
            let mut lines = Lines::new(self.data, &self.chart, &links);
            if self.rows.is_some() {
                // A piece towards elsewhere would be over the next row.
                lines.stubs.clear();
            }
            if self.slide.is_some() {
                // What they go around is another system at each step.
                lines.lines.iter_mut().for_each(Line::straighten);
            }
            self.bridges = Rc::new(lines);
            self.bridges_on = Some(self.chart.clone());
        }
    }

    /// Have the map keep where the character followed is in view, on a
    /// region's or New Eden. Nearby is about them already, and the regions
    /// are all in view.
    fn keep_home(&mut self) {
        let home = self.home.filter(|&h| self.is_on_map(h));
        if let (Some(home), Tab::Region(_) | Tab::NewEden) = (home, self.tab) {
            self.lens.borrow_mut().keep.go_to(home, false);
        }
    }

    /// Show the main's region, unless it's one of the fixed tabs that's open;
    /// with `region`, whatever is.
    fn go_home(&mut self, region: bool) {
        let Some(home) = self.home.filter(|&h| self.is_on_map(h)) else {
            return;
        };
        match self.tab {
            Tab::NewEden | Tab::Regions | Tab::Nearby if !region => {}
            _ => self.go_to_region_of(home),
        }
    }

    /// Show the region of a character's system, in place of the last one that
    /// was opened this way.
    fn go_to_region_of(&mut self, system: usize) {
        let region = self.region_of(system);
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

    /// Why the one of that name, or the main, can't be shown: nobody knows
    /// where they are, or it's on no map.
    fn lost(&self, name: Option<&str>, cx: &gpui::App) -> Option<String> {
        match self.locate(name, cx) {
            // They're in a client: it's only that nothing says where.
            None if let (Some(name), Following::Flying) = (name, &self.settings.following) => {
                Some(format!("{name}'s location isn't known."))
            }
            None if let Some(name) = name => Some(format!(
                "{name} isn't in the game, so there's no location to show."
            )),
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

    /// Bring the one chosen beside Follow to the middle, or `aside`, so many
    /// pixels left and up of it: on this chart if they're on it, else on their
    /// region's. Nothing else changes: not whether they're followed, nor what
    /// Nearby and the jump range are about. Without a place to show, as when
    /// the button is disabled, nothing does.
    fn focus_current(&mut self, aside: (f32, f32), cx: &mut Context<Self>) {
        let there = self.current(cx).map(|(_, system)| system);
        let Some(there) = there.filter(|&s| self.is_on_map(s)) else {
            return;
        };
        let follows = self.about.follows();
        if follows {
            self.set_home(Some(there), cx);
        }
        if self.shows_regions() || !self.is_on_chart(there) {
            self.by_hand(cx, |map, cx| {
                map.go_to_region_of(there);
                if !follows {
                    // Opened by hand, so its alerts count as open too.
                    map.keep_followed(cx);
                }
            });
        }
        self.lens.borrow_mut().look = Some((there, aside));
        self.changed(cx);
    }

    fn set_follow(&mut self, on: bool, cx: &mut Context<Self>) {
        self.by_hand(cx, |map, cx| {
            match on {
                true => map.about = About::Following,
                false => map.stay(),
            }
            // Whom, as following another than the main starts or stops.
            map.set_home(map.main(cx).map(|(_, system)| system), cx);
            if on {
                // Nearby is about them.
                map.go_home(map.tab != Tab::Nearby);
                map.keep_home();
            } else {
                map.keep_followed(cx);
            }
        });
        self.changed(cx);
    }

    /// The region that following opened stays, as those opened by hand.
    fn keep_followed(&mut self, cx: &mut Context<Self>) {
        self.followed = None;
        self.save_regions(cx);
    }

    /// Choose another character to follow and to focus on, or the main.
    fn set_following(&mut self, following: Following, cx: &mut Context<Self>) {
        if following == self.settings.following {
            return;
        }
        self.settings.following = following.clone();
        self.shared
            .edit(cx, move |c| c.map.following = following.clone());
        if self.about.follows() {
            self.set_follow(true, cx);
        }
        cx.notify();
    }

    /// [`Self::turn_to`] the tab the player chose.
    fn open(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.by_hand(cx, |map, cx| map.turn_to(tab, cx));
    }

    /// Show a tab, opening a region's. Another region than the main's
    /// stops following.
    fn turn_to(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Tab::Region(region) = tab {
            if !self.regions.contains(&region) {
                self.regions.push(region);
            }
            if self.home.map(|h| self.region_of(h)) != Some(region) {
                self.stay();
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
        self.by_hand(cx, |map, _| {
            if map.tab == Tab::Region(region) {
                // Its neighbour; New Eden when there's none.
                let next = map.regions.get(at).or(map.regions.last());
                map.tab = next.map_or(Tab::NewEden, |&r| Tab::Region(r));
                map.stay();
            }
        });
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

    /// Do what the player asked for here, and have what it changed there
    /// next time. Only that: a link or a command may have led elsewhere
    /// before, and it wasn't them.
    fn by_hand(&mut self, cx: &mut Context<Self>, act: impl FnOnce(&mut Self, &mut Context<Self>)) {
        let before = self.left_as();
        act(self, cx);
        let now = self.left_as();
        let mut kept = self.settings.clone();
        now.put_changes(&before, &mut kept);
        if kept == self.settings {
            return;
        }
        self.settings = kept;
        self.shared
            .edit(cx, move |c| now.put_changes(&before, &mut c.map));
    }

    fn left_as(&self) -> LeftAs {
        let name = |system: Option<usize>| system.map(|s| self.data.systems[s].name.clone());
        LeftAs {
            tab: match self.tab {
                Tab::NewEden => Some(NEW_EDEN.into()),
                Tab::Regions => Some(REGIONS.into()),
                Tab::Nearby => Some(NEARBY.into()),
                Tab::Region(id) => self.data.region(id).map(|r| r.name.clone()),
            },
            follow: self.about.follows(),
            around: name(self.about.chosen()),
            from: name(self.from),
            feed_open: self.listing,
        }
    }

    /// Bring a system to the middle and pick it: on the chart that's open
    /// if it's there, else on its region's if that's open, else on New
    /// Eden.
    fn show(&mut self, system: usize, cx: &mut Context<Self>) {
        if !self.is_on_map(system) {
            return;
        }
        if self.shows_regions() || !self.is_on_chart(system) {
            let region = self.region_of(system);
            self.tab = if self.regions.contains(&region) {
                Tab::Region(region)
            } else {
                Tab::NewEden
            };
            self.stay();
        }
        self.pick(Some(system), cx);
        let mut lens = self.lens.borrow_mut();
        lens.look = Some((system, (0.0, 0.0)));
        // It's being read: following waits.
        lens.keep.touch();
        drop(lens);
        self.changed(cx);
    }

    fn pick(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        self.lens.borrow_mut().settle = Some(system.is_some());
        // Again: its card may have been out of sight.
        cx.notify();
        if self.picked != system {
            // Its popup said as much as the card.
            let before = self.picked;
            self.picked = system;
            self.close_popups(before, cx);
            // Its menu is a press away.
            if let Some(system) = system {
                (self.shared.structures).update(cx, |s, cx| s.look(system, cx));
            }
        }
    }

    /// Since when a system's intel opens a popup by itself, if it's in
    /// sight and there's room: it's asked for, new, and wasn't closed.
    fn popup_since(&self, system: usize, now: i64, cx: &gpui::App) -> Option<i64> {
        let intel = self.news.get(&system)?;
        let friends = intel.only_friends && !self.turned.contains_key(&system);
        if !self.settings.popups || intel.clear || friends {
            return None;
        }
        // Somebody who watches it says that there's nothing.
        self.intel.get(&system).filter(|i| !i.clear)?;
        let since = self.shared.happened.read(cx).opens(system, intel.time)?;
        let closed = self.closed.get(&system).is_some_and(|&at| since <= at);
        let over = left(now - since, self.popups_stay()) == 0.0;
        (!over && !closed).then_some(since)
    }

    /// For how long a popup that opens by itself does, in seconds.
    fn popups_stay(&self) -> i64 {
        self.settings.popup_secs.into()
    }

    fn opens_popup(&self, system: usize, now: i64, cx: &gpui::App) -> bool {
        self.popup_since(system, now, cx).is_some()
    }

    /// Don't open these by themselves again for the same intel.
    fn close_popups(&mut self, systems: impl IntoIterator<Item = usize>, cx: &mut Context<Self>) {
        for system in systems {
            if let Some(intel) = self.news.get(&system) {
                self.closed.insert(system, intel.time);
            }
        }
        cx.notify();
    }

    /// Chosen as the map's filter: there's nothing to go back to from it.
    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.before = Before::default();
        self.list_waits = false;
        // With the timers listed, if they were.
        let mode = match mode == Mode::Sovereignty && self.settings.timers_open {
            true => Mode::Timers,
            false => mode,
        };
        self.put_mode(mode, cx);
    }

    /// Shows where the sovereignty timers are and lists them, or who holds
    /// what.
    fn show_timers(&mut self, on: bool, cx: &mut Context<Self>) {
        self.before = Before::default();
        self.list_waits = false;
        let mode = if on { Mode::Timers } else { Mode::Sovereignty };
        self.put_mode(mode, cx);
    }

    /// Whether the constellation of a fight is lit on the chart.
    fn lights_fights(&self) -> bool {
        let gap = self.lens.borrow().camera(&self.chart).gap(&self.chart);
        let in_one = |node: &crate::map::chart::Node| {
            let constellation = self.data.systems[node.system].constellation;
            self.painted.fights.contains(&constellation)
        };
        !self.shows_regions()
            && canvas::lights_fights(gap, self.rows.is_some())
            && self.chart.nodes.iter().any(in_one)
    }

    /// Whether the map is about that, as a system's card has it.
    fn is_lit(&self, mode: Mode, system: usize) -> bool {
        let from_there = || self.from.or(self.home) == Some(system);
        self.mode == mode && (mode != Mode::JumpRange || from_there())
    }

    /// Whether the map is about the sites to mine, or a click on a card goes
    /// back to that: they're on the cards until then.
    fn is_mining(&self) -> bool {
        self.mode == Mode::Mining || self.before.0.contains(&Mode::Mining)
    }

    /// A system's card shows something on the map, or goes back if that's
    /// what the map is about. `in_way`: the list of timers would push it away.
    fn filter_by(&mut self, mode: Mode, system: usize, in_way: bool, cx: &mut Context<Self>) {
        self.list_waits = in_way;
        if self.is_lit(mode, system) {
            let before = self.before.back();
            return self.put_mode(before, cx);
        }
        if mode == Mode::JumpRange {
            self.set_from(Some(system), cx);
        }
        self.before.leave(self.mode, mode);
        self.put_mode(mode, cx);
    }

    fn put_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let set = move |s: &mut MapSettings| {
            s.colors = mode.filter().key().into();
            if mode.filter() == Mode::Sovereignty && s.sovereignty_timers {
                s.timers_open = mode == Mode::Timers;
            }
        };
        set(&mut self.settings);
        self.mode = mode_of(&self.settings);
        self.shared.edit(cx, move |c| set(&mut c.map));
        self.ask_prices(cx);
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

    /// The button that lists the intel was dropped there.
    fn set_feed_at(&mut self, at: Option<FeedAt>, cx: &mut Context<Self>) {
        if self.settings.feed_at != at {
            self.settings.feed_at = at;
            self.shared.edit(cx, move |c| c.map.feed_at = at);
            cx.notify();
        }
    }

    fn set_nearby_jumps(&mut self, jumps: u32, cx: &mut Context<Self>) {
        let set = move |settings: &mut MapSettings| match nearby_view(settings) {
            View::Game => settings.nearby_jumps = jumps,
            View::Rows => settings.nearby_rows = jumps,
        };
        set(&mut self.settings);
        self.shared.edit(cx, move |c| set(&mut c.map));
        self.changed(cx);
    }

    fn set_nearby_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.settings.nearby_view = view.key().into();
        self.shared
            .edit(cx, move |c| c.map.nearby_view = view.key().into());
        self.changed(cx);
    }

    /// How many jumps around a system Nearby shows, of so many at most.
    fn nearby_jumps(&self) -> (u32, u32) {
        let settings = &self.settings;
        let (jumps, most) = match nearby_view(settings) {
            View::Game => (settings.nearby_jumps, MOST_JUMPS),
            View::Rows => (settings.nearby_rows, MOST_ROWS),
        };
        (jumps.clamp(1, most), most)
    }

    /// The chart of the systems around one.
    fn around(&self, centre: usize) -> Kind {
        let (jumps, _) = self.nearby_jumps();
        match nearby_view(&self.settings) {
            View::Game => Kind::Nearby { centre, jumps },
            View::Rows => Kind::Rows { centre, jumps },
        }
    }

    /// What's said of a system in its popup, besides the intel.
    fn head(&self, system: usize, cx: &gpui::App) -> popup::Head {
        let intel = self.shared.intel.read(cx);
        let holders = self.status.holders.as_ref();
        let holder = holders.and_then(|holders| {
            let holder = *holders.get(&system)?;
            let name = self.status.names.get(&holder)?;
            Some((holder, name.clone().into()))
        });
        let mine = intel.positions.iter().filter(|(_, at)| *at == system);
        let mine: Vec<&str> = mine.map(|(name, _)| name.as_str()).collect();
        let heard = self.intel.get(&system);
        let hole = intel.wormhole(system);
        let open = hole.is_some_and(Wormhole::is_open);
        popup::Head {
            system,
            only_wormhole: open && heard.is_some_and(|i| i.is_only_a_wormhole()),
            crowd: heard.map(|i| i.crowd).unwrap_or_default(),
            time: heard.map_or(0, |i| i.time),
            clear: heard.is_some_and(|i| i.clear),
            heard: heard.is_some(),
            alerts: self.alerts_of(system, cx),
            watch: self.watch(system, cx),
            bridge: self.bridge_of(system),
            wormhole: hole.cloned(),
            holder,
            jumps: intel.jumps.get(&system).copied(),
            from: None,
            mine: (!mine.is_empty()).then(|| {
                let are = if mine.len() == 1 { "is" } else { "are" };
                format!("{} {are}", mine.join(", ")).into()
            }),
        }
    }

    /// Where a system's Ansiblexes lead, while they're shown.
    fn bridge_of(&self, system: usize) -> Option<gpui::SharedString> {
        let to = self.bridges.from(system);
        let to: Vec<&str> = to.map(|to| self.data.systems[to].name.as_str()).collect();
        (!to.is_empty()).then(|| format!("Ansiblex to {}", to.join(", ")).into())
    }

    /// Whether there's something to say of a system: it's reported, or
    /// watched.
    fn has_news(&self, system: usize) -> bool {
        self.intel.contains_key(&system) || self.eyes.contains_key(&system)
    }

    /// Who watches a system, if somebody does.
    fn watch(&self, system: usize, cx: &gpui::App) -> Option<popup::Watch> {
        let eye = *self.eyes.get(&system)?;
        let sight = self.sights.get(&system);
        // A watcher that sees them too has a name, and a bell.
        let who = self.shared.standings.read(cx).known();
        let watched = sight.is_some_and(|sight| sees_hostiles(sight, &who));
        let own = self.local.get(&system).filter(|_| !watched);
        if let Some(here) = own.filter(|h| h.live && eye == Eye::Hostiles) {
            return Some(popup::Watch {
                eye,
                read: here.read,
                id: None,
                source: Source::Kind(IntelKind::Threats).name().to_string().into(),
                alerts: false,
            });
        }
        let sight = sight?;
        let sources = &self.shared.config(cx).intel.sources;
        let source = sources.iter().find(|s| s.id == sight.source);
        Some(popup::Watch {
            eye,
            read: sight.read.read,
            id: Some(sight.source.clone()),
            source: source.map(|s| s.name.clone()).unwrap_or_default().into(),
            alerts: source.is_none_or(|s| s.alerts_in(system)),
        })
    }

    /// The alerts that ask for what's going on in a system.
    fn alerts_of(&self, system: usize, cx: &gpui::App) -> Vec<String> {
        let entry = self.shared.happened.read(cx).alerted(system);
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
        let who = self.shared.standings.read(cx).known();
        self.shared.pilots.clone().update(cx, |known, cx| {
            let look = Look {
                t,
                now: now(),
                data: self.data,
                known,
                who: &who,
                viewer: Viewer::Map,
                tags: self.settings.tags,
                pictures: self.settings.pictures,
                ages: true,
                links: true,
                // The card.
                all: keys,
                keys,
            };
            draw(&look, cx)
        })
    }

    /// Switch a part of the popups on or off.
    fn set_option(&mut self, set: fn(&mut MapSettings, bool), on: bool, cx: &mut Context<Self>) {
        set(&mut self.settings, on);
        self.shared.edit(cx, move |c| set(&mut c.map, on));
        // Without the timers it's about who holds what.
        if self.mode != mode_of(&self.settings) {
            self.before = Before::default();
            self.mode = mode_of(&self.settings);
            self.changed(cx);
        }
        self.look_for_bridges(cx);
        self.lay_bridges(cx);
        self.lay_own(cx);
        self.look_at_timers(cx);
        cx.notify();
    }

    /// List these kinds of places in the systems' menus, or don't.
    fn list_places(&mut self, kinds: Vec<&'static str>, on: bool, cx: &mut Context<Self>) {
        kinds::switch(&mut self.settings.left_out_places, &kinds, on);
        self.shared.edit(cx, move |c| {
            kinds::switch(&mut c.map.left_out_places, &kinds, on)
        });
        cx.notify();
    }

    fn set_popup_secs(&mut self, secs: u32, cx: &mut Context<Self>) {
        self.settings.popup_secs = secs;
        self.shared.edit(cx, move |c| c.map.popup_secs = secs);
        cx.notify();
    }

    /// Which sites the Mining colours are about.
    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.settings.sites = filter;
        self.shared.edit(cx, move |c| c.map.sites = filter);
        self.changed(cx);
    }

    /// Show the systems around one, and stop following; with None, follow.
    fn set_around(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        if system.is_none() {
            return self.set_follow(true, cx);
        }
        self.by_hand(cx, |map, cx| {
            map.about.choose(system);
            map.set_home(map.main(cx).map(|(_, system)| system), cx);
            map.keep_followed(cx);
        });
        self.changed(cx);
    }

    /// Show how far one can jump from a system; None for from the main's.
    fn set_from(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        self.by_hand(cx, |map, _| map.from = system);
        self.changed(cx);
    }

    /// Whether the ISK per m³ are of the compressed ore.
    pub(super) fn ore_prices(&self, cx: &App) -> Priced {
        self.shared.config(cx).mining.prices
    }

    /// config.toml changed, maybe by hand; or the main is another one.
    fn configured(&mut self, cx: &mut Context<Self>) {
        // Whose prices the ores have is a setting too.
        cx.notify();
        let wanted = self.shared.config(cx).map.clone();
        if wanted != self.settings {
            let mode = mode_of(&wanted);
            if mode != self.mode {
                (self.mode, self.before) = (mode, Before::default());
                self.list_waits = false;
            }
            self.ship = Ship::from_key(&wanted.ship).unwrap_or(Ship::Capital);
            // Open tabs stay as they are: they're this window's.
            self.settings = wanted;
            self.lay_own(cx);
            self.changed(cx);
        }
        let home = self.home;
        self.arrived(cx);
        if home != self.home {
            self.changed(cx);
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.look_at_timers(cx);
        self.work_out();
        self.lay_bridges(cx);
        cx.notify();
    }

    fn wants_timers(&self) -> bool {
        self.settings.sovereignty_timers
    }

    /// Those with a flag. While the map has the timers, their circle says it.
    fn flagged(&self) -> HashMap<usize, canvas::Contest> {
        let now = now();
        let inputs = self.inputs();
        if self.mode == Mode::Timers || !self.settings.sovereignty_timers {
            return HashMap::new();
        }
        // Of two in a system, the first counts.
        let timers = self.timers.iter().rev();
        let flag = |timer: &Contest| canvas::Contest {
            inside: Inside::of_timer(timer, now),
            says: timer_says(timer, &inputs.contested),
        };
        timers.map(|t| (t.system, flag(t))).collect()
    }

    /// Have EVE asked for the sovereignty timers while they're shown, more
    /// often while a fight runs on the chart, and take what's known.
    fn look_at_timers(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shown && self.wants_timers();
        let now = now();
        // With only flags, those of all New Eden aren't watched.
        let watches = self.mode.filter() == Mode::Sovereignty || self.chart.kind != Kind::NewEden;
        let close = wanted.then(|| {
            let timers = self.shared.timers.read(cx);
            (self.timers, self.defenders) = (timers.all().to_vec().into(), timers.names.clone());
            let mut running = self.timers.iter().filter(|t| t.is_running(now));
            watches && running.any(|t| self.chart.node(t.system).is_some())
        });
        if close.is_none() {
            (self.timers, self.defenders) = Default::default();
        }
        (self.shared.timers).update(cx, |t, cx| t.need(Needed::Map, close, cx));
    }

    /// Where Nearby is about, if anywhere.
    fn centre(&self) -> Option<usize> {
        (self.about.centre(self.home)).filter(|&s| self.is_on_map(s))
    }

    /// Which chart a tab has now.
    fn kind(&self, tab: Tab) -> Kind {
        match (tab, self.centre()) {
            (Tab::Region(region), _) => Kind::Region(region),
            (Tab::Nearby, Some(centre)) => self.around(centre),
            _ => Kind::NewEden,
        }
    }

    /// Make the chart and the colours for what's chosen. Both take well
    /// under a frame.
    fn work_out(&mut self) {
        self.take_off();
        let kind = self.kind(self.tab);
        if kind != self.chart.kind {
            if let Kind::Nearby { .. } | Kind::Rows { .. } = self.chart.kind {
                let camera = self.lens.borrow_mut().cameras.remove(&self.chart.kind);
                self.nearby = camera.map(|camera| (self.chart.kind, camera));
            }
            self.keep_zoom(kind);
        }
        if let Kind::Rows { centre, jumps } = kind {
            self.lay_rows(centre, jumps);
        } else if kind != self.chart.kind {
            (self.rows, self.slide, self.seen) = Default::default();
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

    /// Have the rows around another system as close as those there are, and
    /// that system in view: from where the map looks now, as the systems
    /// slide. With another number of jumps they fit.
    fn keep_zoom(&mut self, to: Kind) {
        let centre = zoom_stays(self.chart.kind, to);
        if let Some((centre, (_, camera))) = centre.zip(self.nearby) {
            let mut lens = self.lens.borrow_mut();
            lens.cameras.insert(to, camera);
            lens.keep.go_to(centre, !self.about.follows());
        }
    }

    /// The rows around a system, if they aren't those there are: systems
    /// slide to their new places, unless it's the window that changed.
    fn lay_rows(&mut self, centre: usize, jumps: u32) {
        let mine = self.mine.iter().chain(&self.picked);
        let mut keep: Vec<usize> = self.intel.keys().chain(mine).copied().collect();
        keep.sort_unstable();
        keep.dedup();
        let asked = Asked {
            centre,
            jumps,
            space: self.space,
            keep,
            row_gates: self.settings.nearby_row_gates,
        };
        let last = self.rows.as_deref();
        if last.is_some_and(|last| last.asked == asked) {
            return;
        }
        let rows = Rows::new(self.data, asked, last);
        let slides = last.is_some_and(|last| last.asked.space == self.space);
        self.slide = (slides && self.shown && !self.still)
            .then(|| Slide::new(&self.chart, &self.seen, &rows, Instant::now()))
            .flatten();
        if let (Some(last), false) = (last, slides) {
            // What's in the middle stays there.
            let mut lens = self.lens.borrow_mut();
            let kind = Kind::Rows { centre, jumps };
            let to = lens.keep.goes_to(kind);
            if let Some(camera) = to.or(lens.cameras.get(&kind).copied()) {
                let centre = rows.moved(last, camera.centre);
                lens.cameras.insert(kind, Camera { centre, ..camera });
            }
            lens.keep.stop();
        }
        self.rows = Some(Rc::new(rows));
        self.step_rows();
    }

    /// Have the rows' systems where they are by now.
    fn step_rows(&mut self) {
        let Some(rows) = self.rows.clone() else {
            return;
        };
        let now = Instant::now();
        let slide = self.slide.take().filter(|s| !s.is_over(now) && !self.still);
        let (chart, seen) = match &slide {
            Some(slide) => slide.at(self.data, &rows, now),
            None => (rows.chart(self.data), Seen::new()),
        };
        self.slide = slide;
        (self.chart, self.seen) = (Rc::new(chart), Rc::new(seen));
    }

    /// Whether systems are on their way to their places in the rows.
    fn is_sliding(&self) -> bool {
        let slide = self.slide.as_ref();
        slide.is_some_and(|slide| !slide.is_over(Instant::now()))
    }

    /// Have the rows as they are drawn next, in `space`.
    fn draw_rows(&mut self, space: Space, cx: &App) {
        if self.rows.is_none() && !matches!(self.kind(self.tab), Kind::Rows { .. }) {
            self.space = space;
            return;
        }
        let slid = self.slide.is_some();
        if slid {
            self.step_rows();
        }
        let there = slid && self.slide.is_none();
        let before = self.rows.clone();
        self.space = space;
        if let Kind::Rows { centre, jumps } = self.kind(self.tab) {
            self.lay_rows(centre, jumps);
        }
        let same = match (&before, &self.rows) {
            (Some(before), Some(rows)) => Rc::ptr_eq(before, rows),
            _ => false,
        };
        if there || !same {
            // The colours are about the systems shown.
            self.work_out();
        }
        self.lay_bridges(cx);
    }

    /// What my characters have where, and what to keep up to date of it.
    fn lay_own(&mut self, cx: &mut Context<Self>) {
        let wanted = own::wanted(&self.settings);
        let places = self.shared.places.clone();
        self.own = Rc::new(own::counts(&wanted, &places.read(cx).known));
        let wanted = self.shown.then_some(places::Wanted {
            assets: self.settings.assets,
            clones: self.settings.home_stations || self.settings.jump_clones,
        });
        // This may be called because of a change there.
        cx.defer(move |cx| places.update(cx, |p, cx| p.show(wanted, cx)));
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
            // Only for what's said.
            pictured: &[],
            contested: Contested {
                timers: &self.timers,
                names: Some(&self.defenders),
                now: now(),
            },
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

    /// What ore is worth, while there are sites to show: EVE has other
    /// prices once an hour at most.
    fn ask_prices(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shown && self.is_mining() && !self.sites.is_empty();
        if !wanted || self.prices_next.is_none_or(|next| now() < next) {
            return;
        }
        self.prices_next = None;
        let last = self.prices.clone();
        let asked = cx.background_spawn(async move { load::prices(&Esi, &Disk::shared(), last) });
        cx.spawn(async move |this, cx| {
            let prices = asked.await;
            let _ = this.update(cx, |map, cx| {
                // Without an answer, not at once again.
                map.prices_next = Some(prices.until().max(now() + PRICES_AGAIN));
                map.prices = prices;
                cx.notify();
            });
        })
        .detach();
    }

    /// A system's radius at this zoom.
    fn radius_of(&self, system: usize, gap: f32) -> f32 {
        canvas::radius_of(&self.painted, &self.intel, system, gap)
    }

    /// Whether what's coloured by isn't known yet.
    fn is_waiting(&self) -> bool {
        self.mode.needs_status() && self.painted.legend.is_empty()
    }
}

/// The filters to go back to from those a card set, the last one first.
#[derive(Default)]
struct Before(Vec<Mode>);

impl Before {
    /// The map was about `now` until it's about `next`.
    fn leave(&mut self, now: Mode, next: Mode) {
        if now != next {
            // Each once: going back always ends.
            self.0.retain(|mode| ![now, next].contains(mode));
            self.0.push(now);
        }
    }

    /// Where going back leads.
    fn mode(&self) -> Mode {
        self.0.last().copied().unwrap_or(Mode::Security)
    }

    fn back(&mut self) -> Mode {
        let mode = self.mode();
        self.0.pop();
        mode
    }
}

/// The most jumps around a system: a row past it would be too long to
/// read.
const MOST_JUMPS: u32 = 10;

/// What the map is about: its filter, or the timers that are listed with it.
fn mode_of(settings: &MapSettings) -> Mode {
    match Mode::from_key(&settings.colors) {
        Some(Mode::Sovereignty) if settings.timers_open && settings.sovereignty_timers => {
            Mode::Timers
        }
        mode => mode.unwrap_or(Mode::Security),
    }
}

fn nearby_view(settings: &MapSettings) -> View {
    View::from_key(&settings.nearby_view).unwrap_or(View::Game)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_click_goes_back_to_the_filter_before() {
        let mut before = Before::default();
        assert_eq!(before.back(), Mode::Security, "nothing before");
        before.leave(Mode::Sovereignty, Mode::Jumps);
        assert_eq!(before.mode(), Mode::Sovereignty);
        assert_eq!(before.back(), Mode::Sovereignty);
        assert_eq!(before.mode(), Mode::Security, "and no further");
        // The jump range from another system: still the same filter.
        before.leave(Mode::Mining, Mode::JumpRange);
        before.leave(Mode::JumpRange, Mode::JumpRange);
        assert_eq!(before.back(), Mode::Mining);
        // From one to another and back again, it ends where it began.
        before.leave(Mode::Sovereignty, Mode::Jumps);
        before.leave(Mode::Jumps, Mode::Kills);
        before.leave(Mode::Kills, Mode::Jumps);
        let back = [(); 3].map(|_| before.back());
        assert_eq!(back, [Mode::Kills, Mode::Sovereignty, Mode::Security]);
    }

    #[test]
    fn the_timers_are_shown_with_sovereignty() {
        let mode = |colors: &str, timers_open, sovereignty_timers| {
            mode_of(&MapSettings {
                colors: colors.into(),
                timers_open,
                sovereignty_timers,
                ..MapSettings::default()
            })
        };
        assert_eq!(mode("sovereignty", true, true), Mode::Timers);
        assert_eq!(mode("sovereignty", false, true), Mode::Sovereignty);
        assert_eq!(mode("sovereignty", true, false), Mode::Sovereignty);
        assert_eq!(mode("jumps", true, true), Mode::Jumps);
        assert_eq!(mode("gone", true, true), Mode::Security);
    }

    #[test]
    fn focus_shows_the_one_chosen_beside_follow() {
        let at = |name: &str, system| (name.to_string(), system);
        let positions = [at("Ana Prime", 3), at("Ben Sample", 4), at("Cid Solace", 5)];
        let shown = |following: &Following, flying, main| {
            locate(by_name(following, flying), main, &positions).map(|(name, _)| name.as_str())
        };
        let (ben, cid) = (Some("Ben Sample"), Some("Cid Solace"));
        assert_eq!(shown(&Following::Main, cid, ben), ben);
        assert_eq!(shown(&Following::Flying, cid, ben), cid);
        assert_eq!(shown(&Following::Flying, None, ben), ben, "nobody flown");
        // Where the one flown is isn't known: it's nobody else then.
        assert_eq!(shown(&Following::Flying, Some("Mira Testpilot"), ben), None);
        let named = |name: &str| Following::Character(name.into());
        let ana = Some("Ana Prime");
        assert_eq!(shown(&named("Ana Prime"), cid, ben), ana);
        assert_eq!(shown(&named("Mira Testpilot"), cid, ben), None);
        assert_eq!(shown(&Following::Main, None, None), ana, "no main is set");
    }

    #[test]
    fn distances_start_at_the_one_chosen_if_in_the_game() {
        let at = |name: &str, system| (name.to_string(), system);
        let positions = [at("Ana Prime", 3), at("Ben Sample", 4)];
        let (ana, ben, cid) = (Some("Ana Prime"), Some("Ben Sample"), Some("Cid Solace"));
        let from = |following: &Following, flying, main| {
            starts(by_name(following, flying), main, &positions).map(|(name, _)| name.as_str())
        };
        assert_eq!(from(&Following::Main, ana, ben), ben);
        assert_eq!(from(&Following::Flying, ana, ben), ana);
        assert_eq!(from(&Following::Flying, None, ben), ben, "nobody flown");
        let named = Following::Character("Ben Sample".into());
        assert_eq!(from(&named, ana, ana), ben);
        // Not in the game: the nearest then, not whoever is first.
        assert_eq!(from(&Following::Main, ana, cid), None);
        assert_eq!(from(&Following::Flying, cid, ana), None);
        assert_eq!(from(&Following::Main, ana, None), None, "no main is set");
        assert_eq!(starts(ana, ana, &[]), None, "nobody in the game");
    }

    #[test]
    fn nearby_is_as_in_the_game_unless_it_is_rows() {
        let view = |key: &str| {
            nearby_view(&MapSettings {
                nearby_view: key.into(),
                ..MapSettings::default()
            })
        };
        assert_eq!(nearby_view(&MapSettings::default()), View::Game);
        assert_eq!(view("rows"), View::Rows);
        assert_eq!(view("columns"), View::Game);
    }

    #[test]
    fn rows_are_where_the_window_has_them() {
        let data = eve_data::universe();
        let space = Space {
            size: (900.0, 600.0),
            left: 0.0,
            right: 900.0,
        };
        let asked = Asked {
            centre: data.find("HED-GP").unwrap(),
            jumps: 3,
            space,
            keep: Vec::new(),
            row_gates: true,
        };
        let chart = Rows::new(data, asked, None).chart(data);
        let mut lens = Lens {
            size: space.size,
            look: Some((data.find("SV5-8N").unwrap(), (0.0, 0.0))),
            ..Lens::default()
        };
        // As Back may bring one of another view.
        let other = Camera::fit(&chart, 900.0, 600.0).aside((90.0, 40.0));
        lens.cameras.insert(chart.kind, other);
        lens.go(&chart, None);
        let camera = lens.camera(&chart);
        for node in &chart.nodes {
            let (x, y) = camera.to_screen(node.at, 900.0, 600.0);
            assert!((x - node.at.0).abs() < 0.01 && (y - node.at.1).abs() < 0.01);
        }
    }

    #[test]
    fn back_from_the_games_map_to_rows_and_the_other_way() {
        let data = eve_data::universe();
        let centre = data.find("HED-GP").unwrap();
        let rows = Kind::Rows { centre, jumps: 3 };
        let game = Kind::Nearby { centre, jumps: 3 };
        let camera = Camera::fit(&Chart::new(data, game), 900.0, 600.0);
        let mut lens = Lens::default();
        lens.cameras.insert(game, camera);
        // Left as rows, and it's as in the game now: that fits.
        lens.back_to(game, Some((rows, camera)));
        assert!(lens.cameras.is_empty());
        lens.back_to(rows, Some((game, camera)));
        assert!(lens.cameras.is_empty());
        lens.back_to(rows, Some((rows, camera)));
        assert_eq!(lens.cameras.get(&rows), Some(&camera));
        lens.back_to(rows, None);
        assert!(lens.cameras.is_empty());
    }

    #[test]
    fn a_system_picked_leaves_nearby_where_it_looks() {
        let (home, other) = (Some(1), Some(2));
        let at = |around| At {
            tab: Tab::Nearby,
            around,
            picked: None,
            follow: around.is_none(),
            camera: None,
        };
        let rows = |centre| Kind::Rows { centre, jumps: 3 };
        // The zoom of now, not the one of the chart before.
        assert!(at(None).is_still_shown(Tab::Nearby, rows(1), home));
        assert!(at(other).is_still_shown(Tab::Nearby, rows(2), home));
        // It's about another system, or another tab.
        assert!(!at(None).is_still_shown(Tab::Nearby, rows(2), home));
        assert!(!at(other).is_still_shown(Tab::Nearby, rows(1), home));
        assert!(!at(None).is_still_shown(Tab::NewEden, Kind::NewEden, home));
    }

    #[test]
    fn a_system_picked_during_a_slide_is_where_it_goes() {
        let data = eve_data::universe();
        let (w, h) = (900.0, 600.0);
        let asked = Asked {
            centre: data.find("HED-GP").unwrap(),
            jumps: 3,
            space: Space {
                size: (w, h),
                left: 0.0,
                right: w,
            },
            keep: Vec::new(),
            row_gates: true,
        };
        let rows = Rows::new(data, asked, None);
        let system = data.find("SV5-8N").unwrap();
        let there = rows.chart(data);
        let mut passing = rows.chart(data);
        let node = passing.node(system).unwrap();
        passing.nodes[node].at.0 += 300.0;
        let camera = |chart: &Chart| {
            let mut lens = Lens {
                size: (w, h),
                look: Some((system, (0.0, 0.0))),
                ..Lens::default()
            };
            let close = Camera::fit(chart, w, h).zoom_at(2.0, (0.0, h), (w, h), 1.0, chart);
            lens.cameras.insert(chart.kind, close);
            lens.go(chart, Some(&rows));
            lens.camera(chart)
        };
        assert_eq!(camera(&passing), camera(&there));
    }

    #[test]
    fn a_system_in_zoomed_rows_comes_to_the_middle_as_close_as_it_was() {
        let data = eve_data::universe();
        let (w, h) = (900.0, 600.0);
        let asked = Asked {
            centre: data.find("HED-GP").unwrap(),
            jumps: 3,
            space: Space {
                size: (w, h),
                left: 0.0,
                right: w,
            },
            keep: Vec::new(),
            row_gates: true,
        };
        let chart = Rows::new(data, asked, None).chart(data);
        let system = data.find("SV5-8N").unwrap();
        let mut lens = Lens {
            size: (w, h),
            look: Some((system, (0.0, 0.0))),
            ..Lens::default()
        };
        let close = Camera::fit(&chart, w, h).zoom_at(2.0, (0.0, h), (w, h), 1.0, &chart);
        lens.cameras.insert(chart.kind, close);
        lens.go(&chart, None);
        let camera = lens.camera(&chart);
        assert_eq!(camera.scale, 2.0);
        let at = chart.nodes[chart.node(system).unwrap()].at;
        let (x, y) = camera.to_screen(at, w, h);
        assert!(x > 0.0 && x < w && y > 0.0 && y < h);
        assert_eq!(camera, camera.held(&chart));
    }

    #[test]
    fn the_zoom_stays_after_a_jump_but_not_with_other_jumps_or_another_view() {
        let rows = |centre, jumps| Kind::Rows { centre, jumps };
        assert_eq!(zoom_stays(rows(1, 3), rows(2, 3)), Some(2));
        assert_eq!(zoom_stays(rows(1, 3), rows(1, 4)), None);
        let nearby = Kind::Nearby {
            centre: 2,
            jumps: 3,
        };
        assert_eq!(zoom_stays(nearby, rows(2, 3)), None);
        assert_eq!(zoom_stays(rows(1, 3), nearby), None);
        assert_eq!(zoom_stays(Kind::NewEden, rows(2, 3)), None);
    }

    #[test]
    fn flying_out_of_a_region_starts_where_it_was() {
        let data = eve_data::universe();
        let catch = data.regions.iter().find(|r| r.name == "Catch").unwrap().id;
        let region = Chart::new(data, Kind::Region(catch));
        let mut lens = Lens {
            size: (1280.0, 760.0),
            ..Lens::default()
        };
        let moved = Camera::fit(&region, 1280.0, 760.0).aside((90.0, 40.0));
        lens.cameras.insert(region.kind, moved);
        let into = Flight {
            into: catch,
            back: false,
        };
        lens.fly(into, &Chart::new(data, Kind::NewEden));
        assert!(lens.left_at.is_none());
        // Turned around on the way too.
        lens.fly(Flight { back: true, ..into }, &region);
        let place = |camera: Camera| camera.to_screen(region.nodes[0].at, 1280.0, 760.0);
        assert_eq!(lens.left_at.map(place), Some(place(moved)));
    }

    #[test]
    fn back_in_the_same_tab_leaves_follow_as_it_is() {
        // Left on New Eden while following, to pick a system.
        let at = |tab, around| At {
            tab,
            around,
            picked: None,
            follow: true,
            camera: None,
        };
        // Follow was unticked there since: it's about a system now.
        let chosen = Some(7);
        assert!(!at(Tab::NewEden, None).is_about_another(Tab::NewEden, chosen));
        assert!(at(Tab::NewEden, None).is_about_another(Tab::Nearby, chosen));
        assert!(at(Tab::Nearby, None).is_about_another(Tab::Nearby, chosen));
        assert!(!at(Tab::Nearby, chosen).is_about_another(Tab::Nearby, chosen));
    }

    #[test]
    fn only_what_the_player_changed_is_kept() {
        // A link led to Catch, away from the main.
        let led = LeftAs {
            tab: Some("Catch".into()),
            follow: false,
            around: None,
            from: None,
            feed_open: false,
        };
        let mut kept = MapSettings::default();
        let listed = LeftAs {
            feed_open: true,
            ..led.clone()
        };
        listed.put_changes(&led, &mut kept);
        assert!(kept.feed_open);
        assert!(kept.follow && kept.tab.is_none(), "the link's");
        let picked = LeftAs {
            tab: Some(NEARBY.into()),
            around: Some("Jita".into()),
            ..listed.clone()
        };
        picked.put_changes(&listed, &mut kept);
        assert_eq!(kept.tab.as_deref(), Some(NEARBY));
        assert_eq!(kept.around.as_deref(), Some("Jita"));
        // The link's too, but it would win over the system chosen.
        assert!(!kept.follow);
        let following = LeftAs {
            follow: true,
            around: None,
            ..picked.clone()
        };
        following.put_changes(&picked, &mut kept);
        assert!(kept.follow && kept.around.is_none());
    }
}
