//! The map's window: the tabs and the search, what systems are coloured
//! by, the chart, and over it the popups, the legend, the card of the
//! system picked (`card`), and the button that lists the intel (`feed`),
//! which can be moved anywhere on it.
//!
//! Drag or the arrows move the map, the wheel or + and - zoom, Space or 0
//! shows all of it, Enter where the character chosen beside Follow is (`follow`), F
//! turns following on and off, Escape puts back the button being dragged,
//! else closes the popups, then lets go of the system picked, Ctrl+F
//! searches. On Regions (`regions`) the arrows go from one to the
//! next, and Enter opens it.

mod card;
mod feed;
pub(super) mod follow;
pub(super) mod menu;
mod regions;
mod rows;
mod timers;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    deferred, div, point, prelude::*, px, AnyElement, Bounds, Context, CursorStyle, Div, Entity,
    FocusHandle, Focusable as _, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, RenderImage, Role, ScrollEvent, ScrollHandle, SharedString,
    Stateful, StyleRefinement, Task, WeakEntity, Window,
};

use super::canvas::{self, Hit, Linked, OnTop, Scene, Shaped, Shown, REACH};
use super::own::{self, Face, Own};
use super::regions::Overview;
use super::ships::Ships;
use super::{eyes, popup};
use super::{nearby_view, Map, Shared, Tab};
use crate::clock::ago;
use crate::config::MapSettings;
use crate::eve_login::{Known, Login, Use};
use crate::intel::popup::{Most, Popup};
use crate::intel::positions::now;
use crate::intel::source::Source;
use crate::intel::wormholes::Wormhole;
use crate::map::chart::{Camera, Chart, Kind};
use crate::map::colors::{self, age_color, notes, Contested, Inputs, Inside, Mode};
use crate::map::intel::Age;
use crate::map::jump_range::Ship;
use crate::map::mining::{self, Icons};
use crate::map::popup::{
    contains, left, on_the_way, overlaps, place, steps_in, Area, Room, Spot, STAYS, XY,
};
use crate::map::regions::Way;
use crate::map::search::{self, Found};
use crate::map::ships::{self, Class};
use crate::map::status::Holder;
use crate::map::watch::Eye;
use crate::mining::full::ores;
use crate::mining::settings::Filter;
use crate::panel::app::show_screen;
use crate::panel::kit::frame;
use crate::panel::kit::{
    column, glow, icons, row, set_text, Button, CheckItem, CheckLine, CheckList, Checkbox, Checked,
    Choice, Choices, ContextMenu, Dropdown, Foot, Group, HelpIcon, InputEvent, InputState, Link,
    Note, Tabs, TextInput, Tip as _, Tone, Truncated,
};
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::routes;
use crate::panel::screens::alerts::durations;
use crate::panel::screens::intel_rows::options_button;
use crate::panel::screens::intel_window::{self, IntelWindowView};
use crate::panel::screens::ship_symbols as symbols;
use crate::panel::theme::{color, font, size, text, tokens};
use crate::panel::tokens::{Rgb, Tokens};
use crate::panel::waypoints;
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::{self, Look, Picture};
use crate::structures::{self, kinds};
use card::Card;
use feed::FeedButton;

/// The system whose popup opens under the pointer. Not from its plate: the
/// popup is there instead of that, so it would go from under the pointer,
/// and be back once the popup is closed for it.
fn asks_for_popup(hovered: Option<usize>, own: Option<(usize, Shown, Area)>) -> Option<usize> {
    let on_plate = matches!(own, Some((_, Shown::Plate, _)));
    hovered.filter(|_| !on_plate)
}

/// A press that moves less than this is a click, in pixels.
const CLICK: f32 = 4.0;
/// How far an arrow key moves the map, in pixels, and a key zooms it.
const STEP: f32 = 80.0;
const ZOOM: f32 = 1.25;
/// How far the wheel turns, in pixels, for the map to be e times bigger.
const WHEEL: f32 = 250.0;
const KEYS: &str = "Drag or the arrow keys move the map, the wheel or + and - zoom, \
    Space or 0 shows all of it. In a row per jump, zoom in before you move it. Enter shows where the character chosen beside Follow is, also with Follow off, F turns following on and off, Ctrl+F searches, Esc closes the cards \
    that opened by themselves, then the one of the system you picked, then the Intel list, then the one of sovereignty timers. \
    Click a system for its card, or a region's name to open it. On Regions, the arrow keys choose one \
    and Enter opens it. Right click a system, or press \
    Shift+F10, for what else you can do with it. Drag the Intel List button to move it.";
const TAGS: &str = "What zKillboard says of the pilots.\n\
    Tags: what they're known for, such as Cyno, FC or Ganker.\n\
    Danger: its rating of them, from 0 (snuggly) to 100% (dangerous), red from 50%.";
const TIMERS: &str = "Flags on contested systems, and their list with the Sovereignty filter.";
const SITE_LABELS: &str = "Name each site after its icon, where there's room.\n\
    Needs Pictures, in the map's options.";
/// The most the search lists.
const RESULTS: usize = 10;
/// The most popups that open by themselves, the nearest to my characters
/// first, and the most rows in one.
const POPUPS: usize = 2;
const IN_POPUP: Most = Most {
    pilots: 5,
    ships: 3,
    lost: 1,
};

type Set = fn(&mut MapSettings, bool);

/// A popup that's open.
struct Open {
    system: usize,
    spot: Spot,
    area: Area,
    popup: Rc<Popup>,
    /// The pointer is on its system, or on it.
    pointed: bool,
    /// How much of it is left to see.
    left: f32,
}

/// A colour of the legend.
fn swatch(ink: gpui::Hsla) -> Div {
    div().flex_none().size(size::SWATCH).rounded_full().bg(ink)
}

fn choices<V>(
    values: impl IntoIterator<Item = V>,
    label: impl Fn(&V) -> SharedString,
) -> Vec<Choice<V>> {
    let choice = |value| {
        let label = label(&value);
        Choice::new(value, label)
    };
    values.into_iter().map(choice).collect()
}

/// A field that takes a system; empty for where the main is.
struct SystemField {
    input: Entity<InputState>,
    /// What the state had when last shown here: what's being typed stays
    /// until that changes.
    shown: Option<usize>,
    unknown: bool,
}

impl SystemField {
    fn new(
        window: &mut Window,
        cx: &mut Context<MapView>,
        field: fn(&mut MapView) -> &mut SystemField,
        set: fn(&mut Map, Option<usize>, &mut Context<Map>),
    ) -> (Self, gpui::Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx));
        let sub = cx.subscribe(&input, move |view: &mut MapView, input, ev, cx| {
            if !matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                return;
            }
            let typed = input.read(cx).value().trim().to_string();
            let data = view.state.read(cx).data;
            let system = search::system(data, &typed);
            let field = field(view);
            field.unknown = system.is_none() && !typed.is_empty();
            if !field.unknown && system != field.shown {
                view.state.update(cx, |map, cx| set(map, system, cx));
            }
            cx.notify();
        });
        let field = SystemField {
            input,
            shown: None,
            unknown: false,
        };
        (field, sub)
    }

    fn show(&mut self, system: Option<usize>, name: &str, window: &mut Window, cx: &mut gpui::App) {
        if self.shown != system {
            self.shown = system;
            self.unknown = false;
            set_text(&self.input, name, window, cx);
        }
    }
}

struct Drag {
    last: Point<Pixels>,
    /// How far it went; a click if it hardly did.
    moved: f32,
    /// What was pressed.
    on: Option<Hit>,
}

impl Drag {
    fn is_click(&self) -> bool {
        self.moved <= CLICK
    }
}

/// A part of the map's window, drawn by `MapView` and kept as it is until
/// that changes: the ships between two of them move, and these don't.
struct Part {
    view: WeakEntity<MapView>,
    draw: fn(&mut MapView, &mut Window, &mut Context<MapView>) -> AnyElement,
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draw = self.draw;
        let drawn = self.view.update(cx, |view, cx| draw(view, window, cx));
        drawn.unwrap_or_else(|_| div().into_any_element())
    }
}

pub struct MapView {
    /// What's under the ships, the ships, and what's over them.
    under: Entity<Part>,
    ships: Entity<Ships>,
    over: Entity<Part>,
    /// The button that lists the intel, over them all.
    feed: Entity<FeedButton>,
    state: Entity<Map>,
    focus: FocusHandle,
    shaped: Rc<RefCell<Shaped>>,
    on_top: Rc<RefCell<OnTop>>,
    search: Entity<InputState>,
    results: Vec<Found>,
    /// The one Enter takes.
    result: usize,
    mode: Choices<Choice<Mode>>,
    filter: Choices<Choice<Filter>>,
    ship: Choices<Choice<Ship>>,
    level: Choices<Choice<u8>>,
    jumps: Choices<Choice<u32>>,
    /// How long popups do.
    stay: Choices<Choice<u32>>,
    following_whom: Choices<Choice<crate::config::Following>>,
    from: SystemField,
    around: SystemField,
    /// A system.
    hovered: Option<usize>,
    /// The region whose name the pointer is over.
    over_region: Option<u32>,
    /// The one the arrow keys chose last, and whether they did since the
    /// pointer moved.
    chosen_region: Option<u32>,
    by_key: bool,
    /// The popups of the last frame, and the systems whose popup would
    /// have opened as well with fewer of them, or more room.
    popups: Vec<Open>,
    left_out: Vec<usize>,
    /// While one fades.
    soon: Option<Task<()>>,
    /// Whose popup the pointer is on, as it was then: its rows stay in
    /// their places, whatever comes in meanwhile.
    held: Option<(usize, Rc<Popup>)>,
    /// Where the pointer was last, from the map's corner.
    pointer: Option<XY>,
    /// Where the system pointed at was drawn, from the map's corner.
    system_at: XY,
    /// The intel in the card of the last frame. It stays as it is while the
    /// pointer or the keyboard is on the card: nothing moves under them.
    details: Option<(usize, Rc<card::Details>)>,
    over_card: bool,
    /// The row the keyboard is on.
    row: Option<usize>,
    rows: ScrollHandle,
    card: Option<Card>,
    /// What there was room for it in, in the last frame.
    card_in: Option<card::In>,
    /// The intel, while it's listed.
    list: Option<(Entity<IntelWindowView>, gpui::Subscription)>,
    /// The keyboard goes to the choice of which intel with the next
    /// frame.
    to_choice: bool,
    /// New Eden's regions: where they go, and as they were drawn last.
    regions: regions::Layout,
    overview: Option<Rc<Overview>>,
    /// The sites to mine in the card, and the system they're of.
    sites_scroll: ScrollHandle,
    sites_of: Option<usize>,
    /// The site whose row is open, and the one the keyboard is on.
    site_open: Option<card::SiteKey>,
    site_focused: Option<usize>,
    /// The one opened just now, to have all of in sight.
    site_shown: Option<usize>,
    /// Where the list was drawn, from the map's corner.
    list_at: Rc<Cell<Option<Area>>>,
    /// The same of the sovereignty timers.
    timers_at: Rc<Cell<Option<Area>>>,
    timers_scroll: ScrollHandle,
    /// Which of the list's lines had the keyboard.
    timer_focused: Option<usize>,
    /// What the keyboard is on inside the card.
    card_focus: FocusHandle,
    /// Where the legend was drawn, from the map's corner.
    legend_at: feed::LegendAt,
    /// And the buttons at the bottom right.
    buttons_at: Rc<Cell<Option<Area>>>,
    drag: Option<Drag>,
    /// The portraits of who's in each system.
    faces: HashMap<usize, Vec<Face>>,
    /// Pictures of what's mined at the sites, by its type, as big as by a
    /// system's name.
    ores: HashMap<u32, Arc<RenderImage>>,
    /// The logos of who holds the systems in sight.
    logos: HashMap<Holder, Arc<RenderImage>>,
    /// Who has one or may get one: their systems don't need their name.
    with_logo: HashSet<Holder>,
    /// What the pointer is on by a system's name, and where in the window.
    own: Option<(usize, Shown, Area)>,
    /// What a right click on a system opens, and the system it's of.
    menu: Entity<ContextMenu>,
    menu_of: Option<(usize, menu::From)>,
    /// The field for which places the systems' menus list.
    kinds: Entity<CheckList>,
    /// Following's glide, or its wait.
    following: Option<Task<()>>,
    /// Whether Nearby's systems are on their way to their rows.
    sliding: bool,
    /// The chart and the size of the last frame, and whether cards choose
    /// their places anew: the rows are others.
    drawn: Option<(Kind, XY)>,
    anew: bool,
    _subs: Vec<gpui::Subscription>,
}

impl MapView {
    pub fn new(
        state: Entity<Map>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (mode, pick_mode) = Choices::searched(window, cx, |view: &mut Self, mode, _, cx| {
            view.state.update(cx, |map, cx| map.set_mode(mode, cx))
        });
        let (ship, pick_ship) = Choices::new(window, cx, |view: &mut Self, ship, _, cx| {
            view.state.update(cx, |map, cx| map.set_ship(ship, cx))
        });
        let (filter, pick_filter) = Choices::new(window, cx, |view: &mut Self, filter, _, cx| {
            (view.state).update(cx, |map, cx| map.set_filter(filter, cx))
        });
        let (level, pick_level) = Choices::new(window, cx, |view: &mut Self, level, _, cx| {
            (view.state).update(cx, |map, cx| map.set_calibration(level, cx))
        });
        let (jumps, pick_jumps) = Choices::new(window, cx, |view: &mut Self, jumps, _, cx| {
            (view.state).update(cx, |map, cx| map.set_nearby_jumps(jumps, cx))
        });
        let (stay, pick_stay) = Choices::new(window, cx, |view: &mut Self, secs, _, cx| {
            (view.state).update(cx, |map, cx| map.set_popup_secs(secs, cx))
        });
        let (following_whom, pick_whom) =
            Choices::new(window, cx, |view: &mut Self, whom, _, cx| {
                (view.state).update(cx, |map, cx| map.set_following(whom, cx))
            });
        let (from, type_from) = SystemField::new(window, cx, |v| &mut v.from, Map::set_from);
        let (around, type_around) =
            SystemField::new(window, cx, |v| &mut v.around, Map::set_around);
        let search = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe_in(&search, window, |view, _, ev, window, cx| match ev {
            // Emptied by a choice, it doesn't say so: what was found before is
            // only good for what's there now.
            InputEvent::Change | InputEvent::Focus => view.look_up(cx),
            InputEvent::PressEnter { .. } if !view.typed(cx).is_empty() => {
                if let Some(&found) = view.results.get(view.result) {
                    view.choose(found, window, cx);
                }
            }
            InputEvent::Blur => cx.notify(),
            _ => {}
        });
        let changed = cx.observe_in(&state, window, |view, _, window, cx| {
            view.sync(window, cx);
            cx.notify();
        });
        let focus = cx.focus_handle().tab_stop(true);
        window.focus(&focus, cx);
        let view = cx.weak_entity();
        let part = |draw, cx: &mut Context<Self>| {
            let view = view.clone();
            cx.new(|_| Part { view, draw })
        };
        let ships = state.clone();
        let (legend_at, buttons_at): (feed::LegendAt, feed::Drawn) = Default::default();
        let feed = {
            let (state, view) = (state.clone(), cx.weak_entity());
            let off = (legend_at.clone(), buttons_at.clone());
            cx.new(|cx| FeedButton::new(state, view, off, window, cx))
        };
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let kinds =
            cx.new(|cx| CheckList::new("Places in Menus", window, cx).all_called("All Types"));
        let mut view = MapView {
            under: part(Self::under, cx),
            ships: cx.new(|_| Ships::new(ships)),
            over: part(Self::over, cx),
            feed,
            state,
            focus,
            shaped: Rc::default(),
            on_top: Rc::default(),
            search,
            results: Vec::new(),
            result: 0,
            mode,
            ship,
            filter,
            level,
            jumps,
            stay,
            following_whom,
            from,
            around,
            hovered: None,
            over_region: None,
            chosen_region: None,
            by_key: false,
            popups: Vec::new(),
            left_out: Vec::new(),
            soon: None,
            held: None,
            pointer: None,
            system_at: (0.0, 0.0),
            details: None,
            over_card: false,
            row: None,
            rows: ScrollHandle::new(),
            card: None,
            card_in: None,
            list: None,
            to_choice: false,
            regions: regions::Layout::default(),
            overview: None,
            sites_scroll: ScrollHandle::new(),
            sites_of: None,
            site_open: None,
            site_focused: None,
            site_shown: None,
            list_at: Rc::default(),
            timers_at: Rc::default(),
            timers_scroll: ScrollHandle::new(),
            timer_focused: None,
            card_focus: cx.focus_handle(),
            legend_at,
            buttons_at,
            drag: None,
            faces: HashMap::new(),
            ores: HashMap::new(),
            logos: HashMap::new(),
            with_logo: HashSet::new(),
            own: None,
            menu_of: None,
            kinds: kinds.clone(),
            following: None,
            sliding: false,
            drawn: None,
            anew: false,
            _subs: vec![
                pick_mode,
                pick_ship,
                pick_filter,
                pick_level,
                pick_jumps,
                pick_stay,
                pick_whom,
                type_from,
                type_around,
                typed,
                changed,
                cx.observe_self(|view, cx| {
                    view.under.update(cx, |_, cx| cx.notify());
                    view.over.update(cx, |_, cx| cx.notify());
                }),
                // The colours may be others.
                cx.observe(&shared.store, |_, _, cx| cx.notify()),
                cx.observe(&menu, |view, _, cx| view.show_menu_of(cx)),
                cx.subscribe(&kinds, |view, _, ev: &Checked, cx| {
                    view.kind_checked(*ev, cx)
                }),
                routes::keep_up(&menu, shared, cx),
                // How a route that was sent went.
                cx.observe(&shared.waypoints, |_, _, cx| cx.notify()),
                cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            ],
            menu,
        };
        view.sync(window, cx);
        view
    }

    /// State → widgets.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_kinds(cx);
        let map = self.state.read(cx);
        let (data, mode, ship) = (map.data, map.mode, map.ship);
        let (level, (jumps, most)) = (map.settings.jump_calibration, map.nearby_jumps());
        let (from, around) = (map.from, map.about.chosen());
        let (filter, stay) = (map.settings.sites, map.settings.popup_secs);
        let name = |system: Option<usize>| system.map_or("", |s| data.systems[s].name.as_str());
        let modes = Mode::GROUPS.map(|(title, modes)| {
            let modes = modes
                .iter()
                .map(|&m| Choice::new(m, m.name()).finds(m.finds()));
            Group::new(title, modes.collect())
        });
        self.mode
            .set_groups(modes.into(), Some(&mode.filter()), window, cx);
        let ships = choices(Ship::ALL, |s| s.name().into());
        self.ship.set(ships, Some(&ship), window, cx);
        let filters = Filter::ALL.map(|(filter, label)| Choice::new(filter, label));
        self.filter.set(filters.into(), Some(&filter), window, cx);
        let levels = choices((0..=5).rev(), |l| format!("Level {l}").into());
        self.level.set(levels, Some(&level), window, cx);
        let counts = choices(1..=most, |n| match n {
            1 => "1 Jump".into(),
            n => format!("{n} Jumps").into(),
        });
        self.jumps.set(counts, Some(&jumps), window, cx);
        self.stay
            .set(durations(&STAYS, stay), Some(&stay), window, cx);
        self.from.show(from, name(from), window, cx);
        self.around.show(around, name(around), window, cx);
        self.sync_following(window, cx);
        self.sync_list(window, cx);
    }

    /// The list is made when it's shown.
    fn sync_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let (listing, picked, shared) = (map.listing, map.picked, map.shared.clone());
        let state = map.list.clone();
        if !listing {
            self.list = None;
            return;
        }
        let (list, _) = self.list.get_or_insert_with(|| {
            let place = intel_window::Place::Map;
            let list = cx.new(|cx| IntelWindowView::new(state, place, &shared, window, cx));
            let sub = cx.subscribe_in(&list, window, Self::listed);
            (list, sub)
        });
        list.update(cx, |list, cx| list.set_picked(picked, cx));
    }

    /// What the list asks for.
    fn listed(
        &mut self,
        _: &Entity<IntelWindowView>,
        ev: &intel_window::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            intel_window::Event::Pick(system) => {
                let system = *system;
                (self.state).update(cx, |map, cx| map.look_at(system, cx));
            }
            intel_window::Event::Menu(system, at, by_key) => {
                self.open_menu(*system, menu::From::List, *at, *by_key, window, cx)
            }
            intel_window::Event::Close => self.show_list(false, window, cx),
        }
    }

    /// What's in the search field.
    fn typed(&self, cx: &gpui::App) -> String {
        self.search.read(cx).value().trim().to_string()
    }

    fn look_up(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        self.results = search::search(self.state.read(cx).data, &typed, RESULTS);
        self.result = 0;
        cx.notify();
    }

    fn choose(&mut self, found: Found, window: &mut Window, cx: &mut Context<Self>) {
        self.results.clear();
        set_text(&self.search, "", window, cx);
        window.focus(&self.focus, cx);
        self.state.update(cx, |map, cx| match found {
            Found::System(system) => map.find(system, cx),
            Found::Region(region) => map.open(Tab::Region(region), cx),
        });
        cx.notify();
    }

    fn search_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.results.len().saturating_sub(1);
        match ev.keystroke.key.as_str() {
            "down" => self.result = (self.result + 1).min(last),
            "up" => self.result = self.result.saturating_sub(1),
            "escape" => {
                self.results.clear();
                set_text(&self.search, "", window, cx);
                window.focus(&self.focus, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Move or zoom: `f` takes the camera, the chart, and the window's
    /// size.
    fn look(
        &mut self,
        f: impl FnOnce(Camera, &Chart, (f32, f32)) -> Option<Camera>,
        cx: &mut Context<Self>,
    ) {
        let map = self.state.read(cx);
        // They're all in sight.
        if map.shows_regions() {
            return;
        }
        let mut lens = map.lens.borrow_mut();
        lens.keep.touch();
        let camera = f(lens.camera(&map.chart), &map.chart, lens.size);
        match camera {
            Some(camera) => lens.cameras.insert(map.chart.kind, camera),
            None => lens.cameras.remove(&map.chart.kind),
        };
        drop(lens);
        cx.notify();
    }

    fn zoom(&mut self, factor: f32, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.look(
            |camera, chart, (w, h)| {
                let at = at.unwrap_or((w / 2.0, h / 2.0));
                // Smaller beside the list.
                let fitted = Camera::fit(chart, w, h).scale.min(camera.scale);
                Some(camera.zoom_at(factor, at, (w, h), fitted, chart))
            },
            cx,
        );
    }

    /// Ctrl+F and Escape, wherever the focus is.
    fn window_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = &ev.keystroke.modifiers;
        match ev.keystroke.key.as_str() {
            "f" if modifiers.control => self.search.update(cx, |s, cx| s.focus(window, cx)),
            "escape" if !modifiers.modified() => self.escape(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Put the button back while it's dragged; else let go of the region the
    /// keys chose; else close the popups that
    /// opened by themselves; without any, the card; without that, the list.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.feed.read(cx).is_held() {
            self.feed.update(cx, |feed, cx| feed.cancel(cx));
            return;
        }
        if self.by_key && self.lit_region(window, cx).is_some() {
            self.by_key = false;
            return cx.notify();
        }
        let map = self.state.read(cx);
        let by_itself = |system: &usize| map.opens_popup(*system, now(), cx);
        let (picked, listing) = (map.picked.is_some(), map.listing);
        // One out of sight goes last.
        let picked = picked && !map.shows_regions() && (self.card.is_some() || !listing);
        if self.popups.iter().any(|p| by_itself(&p.system)) {
            // Those out of sight too, or under the list.
            let new = map.news.keys().copied().filter(by_itself).collect();
            self.close_popups(new, cx);
        } else if picked {
            self.unpick(window, cx);
        } else if listing {
            self.show_list(false, window, cx);
        } else if self.timers_open(cx).is_some() {
            self.state.update(cx, |map, cx| map.show_timers(false, cx));
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let modifiers = &ev.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        if key == "menu" || (key == "f10" && modifiers.shift) {
            cx.stop_propagation();
            return self.open_menu_by_key(window, cx);
        }
        // Typed into the list's search.
        if self.list_has_focus(window, cx) {
            return;
        }
        if self.state.read(cx).shows_regions() && self.focus.is_focused(window) {
            let way = match key {
                "left" => Some(Way::Left),
                "right" => Some(Way::Right),
                "up" => Some(Way::Up),
                "down" => Some(Way::Down),
                _ => None,
            };
            let lit = self.lit_region(window, cx).filter(|_| key == "enter");
            if let Some(way) = way {
                self.step_region(way, window, cx);
            } else if let Some(region) = lit {
                // Lit again on the way back.
                (self.chosen_region, self.by_key) = (Some(region), true);
                self.over_region = None;
                (self.state).update(cx, |map, cx| map.open(Tab::Region(region), cx));
            }
            if way.is_some() || lit.is_some() {
                return cx.stop_propagation();
            }
        }
        let mut pan = |dx, dy| self.look(|c, chart, _| Some(c.pan(dx, dy, chart)), cx);
        match key {
            "left" => pan(STEP, 0.0),
            "right" => pan(-STEP, 0.0),
            "up" => pan(0.0, STEP),
            "down" => pan(0.0, -STEP),
            "+" | "=" => self.zoom(ZOOM, None, cx),
            "-" => self.zoom(1.0 / ZOOM, None, cx),
            "0" => self.fit(cx),
            // A button or a row over the map takes these for itself.
            "enter" if self.focus.is_focused(window) => self.focus_current(cx),
            "space" if self.focus.is_focused(window) => self.fit(cx),
            "f" => {
                let follow = !self.state.read(cx).about.follows();
                self.state.update(cx, |map, cx| map.set_follow(follow, cx));
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Show all of the chart, beside the list.
    fn fit(&mut self, cx: &mut Context<Self>) {
        let beside = self.beside(cx);
        let fit = |_, chart: &Chart, (w, h): (f32, f32)| {
            let (wide, on_left) = beside?;
            let fit = Camera::fit(chart, w - wide, h);
            let left = if on_left { -wide } else { wide };
            Some(fit.aside((left / 2.0, 0.0)))
        };
        self.look(fit, cx);
    }

    /// Show where the one chosen beside Follow is, in the middle of what nothing
    /// covers.
    fn focus_current(&mut self, cx: &mut Context<Self>) {
        let aside = self.middle_aside(cx);
        (self.state).update(cx, |map, cx| map.focus_current(aside, cx));
    }

    /// How far left and up of the window's middle that of what nothing
    /// covers is: beside the list, above the legend.
    fn middle_aside(&self, cx: &gpui::App) -> (f32, f32) {
        let left = match self.beside(cx) {
            Some((wide, true)) => -wide / 2.0,
            Some((wide, false)) => wide / 2.0,
            None => 0.0,
        };
        let (w, h) = self.state.read(cx).lens.borrow().size;
        // Above the legend if it's there.
        let legend = self.legend_at.get().filter(|((_, top), (right, _))| {
            let room = f32::from(size::S24);
            w / 2.0 - left < right + room && h / 2.0 > top - room
        });
        let up = legend.map_or(0.0, |((_, top), _)| (h - top) / 2.0);
        (left, up)
    }

    /// Close the card. The keyboard goes back to the map if it was on it.
    fn unpick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.card_focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        self.state.update(cx, |map, cx| map.pick(None, cx));
    }

    /// List the intel, or put the list away.
    fn show_list(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on && self.list_has_focus(window, cx) {
            window.focus(&self.focus, cx);
        }
        self.state.update(cx, |map, cx| map.list(on, cx));
    }

    fn list_has_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        let list = self.list.as_ref();
        list.is_some_and(|(list, _)| list.read(cx).has_focus(window, cx))
    }

    /// Close these popups, and don't open others in their place.
    fn close_popups(&mut self, mut systems: Vec<usize>, cx: &mut Context<Self>) {
        if (self.hovered).is_some_and(|hovered| systems.contains(&hovered)) {
            (self.hovered, self.held) = (None, None);
        }
        systems.append(&mut self.left_out);
        self.state
            .update(cx, |map, cx| map.close_popups(systems, cx));
        cx.notify();
    }

    fn hit(&self, at: Point<Pixels>, cx: &gpui::App) -> Option<Hit> {
        let map = self.state.read(cx);
        let hit = map.lens.borrow().hit(at, &map.chart);
        hit
    }

    fn press(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.drag = Some(Drag {
            last: ev.position,
            moved: 0.0,
            on: self.hit(ev.position, cx),
        });
        cx.notify();
    }

    /// What's done with a system, not with a region or what's between them.
    fn right(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            return;
        }
        window.focus(&self.focus, cx);
        let map = self.state.read(cx);
        let system = match self.hit(ev.position, cx) {
            Some(Hit::Node(node)) => Some(map.chart.nodes[node].system),
            // Its name too, but not one that opens a region.
            None => {
                let lens = map.lens.borrow();
                let named = lens.named(ev.position);
                named.filter(|_| !lens.is_shared(ev.position))
            }
            Some(Hit::Region(_)) => None,
        };
        if let Some(system) = system {
            self.open_menu(system, menu::From::Map, ev.position, None, window, cx);
        }
    }

    fn pointer(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.pressed_button.is_none() {
            // Let go outside the window.
            if self.drag.take().is_some() {
                cx.notify();
            }
        }
        if let Some(drag) = &mut self.drag {
            let by = ev.position - drag.last;
            let (dx, dy) = (f32::from(by.x), f32::from(by.y));
            drag.last = ev.position;
            drag.moved += dx.hypot(dy);
            self.look(|c, chart, _| Some(c.pan(dx, dy, chart)), cx);
            return;
        }
        let at = Some(self.on_map(ev.position, cx));
        let rests = std::mem::replace(&mut self.pointer, at) == at;
        // It's told again as the map is drawn: the keys chose since.
        if self.is_on_its_way() || (rests && self.state.read(cx).shows_regions()) {
            return;
        }
        let hit = self.hit(ev.position, cx);
        let map = self.state.read(cx);
        let hovered = match hit {
            Some(Hit::Node(node)) => Some(map.chart.nodes[node].system),
            _ => None,
        };
        let over_region = match hit {
            Some(Hit::Region(region)) => Some(region),
            _ => None,
        };
        let own = map.lens.borrow().own(ev.position);
        let by_key = self.by_key && map.shows_regions();
        if by_key {
            self.by_key = false;
        }
        if by_key || (hovered, over_region, own) != (self.hovered, self.over_region, self.own) {
            (self.hovered, self.over_region, self.own) = (hovered, over_region, own);
            cx.notify();
        }
    }

    fn release(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if !self.drag.take().is_some_and(|d| d.is_click()) {
            return;
        }
        if self.state.read(cx).lens.borrow().is_shared(ev.position) {
            return;
        }
        let hit = self.hit(ev.position, cx);
        self.state.update(cx, |map, cx| match hit {
            Some(Hit::Node(node)) => {
                let system = map.chart.nodes[node].system;
                map.pick(Some(system), cx)
            }
            Some(Hit::Region(region)) => map.open(Tab::Region(region), cx),
            None => map.pick(None, cx),
        });
    }

    /// The pointer came over the map, or left it.
    fn enter(&mut self, over: &bool, window: &mut Window, cx: &mut Context<Self>) {
        if *over {
            return;
        }
        let at = self.on_map(window.mouse_position(), cx);
        self.pointer = None;
        self.over_region = None;
        self.own = None;
        // Onto a popup: that one is pointed at now.
        let onto = self.popups.iter().find(|p| contains(p.area, at));
        self.hovered = onto.map(|p| p.system);
        cx.notify();
    }

    fn on_map(&self, at: Point<Pixels>, cx: &gpui::App) -> XY {
        let origin = self.state.read(cx).lens.borrow().origin;
        (f32::from(at.x) - origin.0, f32::from(at.y) - origin.1)
    }

    /// Whether the pointer is between a system pointed at and its popup.
    fn is_on_its_way(&self) -> bool {
        let pointed = self.popups.iter().find(|p| p.pointed);
        let (Some(open), Some(pointer)) = (pointed, self.pointer) else {
            return false;
        };
        on_the_way(pointer, self.system_at, open.area, REACH)
    }

    /// The pointer came over a popup, or left it.
    fn enter_popup(&mut self, system: usize, over: bool, window: &Window, cx: &mut Context<Self>) {
        if over {
            let there = self.popups.iter().find(|p| p.system == system);
            self.held = there.map(|p| (system, p.popup.clone()));
            self.hovered = Some(system);
            self.over_region = None;
        } else if self.held.as_ref().is_some_and(|(s, _)| *s == system) {
            self.held = None;
            self.pointer = Some(self.on_map(window.mouse_position(), cx));
            if !self.is_on_its_way() {
                self.hovered = None;
            }
        }
        cx.notify();
    }

    /// Hold a popup only while it's there and pointed at. A popup that goes
    /// away under the pointer (its system picked, the map moved) has no
    /// hover-out, and held on, its next one shows what was known then.
    fn let_go_of_gone(&mut self) {
        let there = |(system, _): &(usize, Rc<Popup>)| {
            self.hovered == Some(*system) && self.popups.iter().any(|p| p.system == *system)
        };
        if !self.held.as_ref().is_some_and(there) {
            self.held = None;
        }
    }

    fn wheel(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let turned = f32::from(ev.delta.pixel_delta(size::S24).y);
        let origin = self.state.read(cx).lens.borrow().origin;
        let at = (
            f32::from(ev.position.x) - origin.0,
            f32::from(ev.position.y) - origin.1,
        );
        self.zoom((turned / WHEEL).exp(), Some(at), cx);
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Tabs {
        let map = self.state.read(cx);
        let tabs = map.tabs();
        let label = |tab: &Tab| -> SharedString {
            match tab {
                Tab::NewEden => "New Eden".into(),
                Tab::Regions => "Regions".into(),
                Tab::Nearby => "Nearby".into(),
                Tab::Region(id) => {
                    let region = map.data.region(*id);
                    region.map_or(String::new(), |r| r.name.clone()).into()
                }
            }
        };
        let labels: Vec<SharedString> = tabs.iter().map(label).collect();
        let selected = tabs.iter().position(|t| *t == map.tab).unwrap_or(0);
        let (select, close) = (self.state.clone(), self.state.clone());
        let at = tabs.clone();
        Tabs::new("map", labels)
            .selected(selected)
            .closable_from(3)
            .on_select(move |i, _, cx| select.update(cx, |map, cx| map.open(at[i], cx)))
            .on_close(move |i, _, cx| {
                if let Tab::Region(region) = tabs[i] {
                    close.update(cx, |map, cx| map.close(region, cx));
                }
            })
    }

    fn search_box(&self, t: &Tokens, window: &Window, cx: &mut Context<Self>) -> Div {
        let map = self.state.read(cx);
        let results = self.results.iter().enumerate().map(|(i, &found)| {
            let (name, detail) = match found {
                Found::Region(id) => (map.data.region(id).map(|r| &r.name), "Region".to_string()),
                Found::System(s) => {
                    let s = &map.data.systems[s];
                    let region = map.data.region(s.region).map_or("", |r| r.name.as_str());
                    (Some(&s.name), region.to_string())
                }
            };
            let picked = i == self.result;
            div()
                .id(("result", i))
                .group("result")
                .flex()
                .items_center()
                .justify_between()
                .gap(size::S8)
                .h(size::TABLE_ROW)
                .px(size::S8)
                .cursor_pointer()
                .when(picked, |d| d.bg(color(t.selected_item)))
                .when(!picked, |d| d.hover(|s| s.bg(color(t.hover))))
                .active(|s| s.bg(color(t.pressed)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        // Focusing the map is this press's, not the list's.
                        window.prevent_default();
                        view.choose(found, window, cx)
                    }),
                )
                .child(div().flex_none().child(name.cloned().unwrap_or_default()))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        // Too faint on the fills of a row.
                        .text_color(color(if picked { t.text } else { t.text_secondary }))
                        .group_hover("result", |s| s.text_color(color(t.text)))
                        .child(detail),
                )
        });
        let focused = self.search.read(cx).focus_handle(cx).is_focused(window);
        let open = focused && !self.typed(cx).is_empty();
        let nothing = self.results.is_empty();
        let list = column(gpui::Pixels::ZERO)
            .absolute()
            .top(size::CONTROL)
            .right_0()
            .w(size::MAP_RESULTS)
            .occlude()
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_popup))
            .text_size(text::DETAIL)
            .children(results)
            .when(nothing, |d| {
                let text = color(t.text_secondary);
                d.child(
                    div()
                        .p(size::S8)
                        .text_color(text)
                        .child("No system or region"),
                )
            });
        div()
            .relative()
            .flex_none()
            .w(size::MAP_SEARCH)
            .capture_key_down(cx.listener(Self::search_key))
            .child(TextInput::new(&self.search).placeholder("Search").search())
            .when(open, |d| d.child(deferred(list)))
    }

    fn options(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let map = self.state.read(cx);
        let open = map.settings.options_open;
        let wide = |width: Pixels| div().flex_none().w(width);
        let label = |said: &'static str| {
            div()
                .flex_none()
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child(said)
        };
        let home = map.home.map(|h| map.data.systems[h].name.as_str());
        let whose = match map.chosen() {
            Some(name) if map.main(cx).is_none() => format!("{name}, not in the game"),
            Some(name) => name.to_string(),
            None => "main".into(),
        };
        let field = |field: &SystemField, name: &'static str| {
            let placeholder = match home {
                Some(home) => format!("{home} ({whose})"),
                None => "System".to_string(),
            };
            let input = TextInput::new(&field.input)
                .placeholder(placeholder)
                .accessibility_label(name);
            row()
                .flex_none()
                .child(label(name))
                .child(wide(size::MAP_SEARCH).child(input))
                .when(field.unknown, |d| {
                    d.child(Note::new("No such system", Tone::Negative).dense())
                })
        };
        let labels = map.settings.site_labels;
        row()
            .child(label("Map Filter").w(size::MAP_OPTIONS_LABEL))
            .child(
                wide(size::MAP_COLORS)
                    .child(Dropdown::new(&self.mode).accessibility_label("Map Filter")),
            )
            .when(map.mode == Mode::JumpRange, |d| {
                let level =
                    Dropdown::new(&self.level).accessibility_label("Jump Drive Calibration");
                d.child(
                    wide(size::MAP_SHIP)
                        .child(Dropdown::new(&self.ship).accessibility_label("Ship")),
                )
                .child(
                    div()
                        .id("calibration")
                        .flex_none()
                        .w(size::MAP_NUMBER)
                        .tip("Jump Drive Calibration")
                        .child(level),
                )
                .child(field(&self.from, "From"))
            })
            .when(map.mode == Mode::Mining, |d| {
                d.child(
                    wide(size::MAP_NUMBER)
                        .child(Dropdown::new(&self.filter).accessibility_label("Sites")),
                )
                .child(
                    div()
                        .id("site-labels-tip")
                        .flex_none()
                        // Apart from the next option, as Follow's are.
                        .mr(size::S8)
                        .tip(SITE_LABELS)
                        .child(
                            self.option("site-labels", "Site Labels", labels, |s, on| {
                                s.site_labels = on
                            })
                            .disabled(!map.settings.pictures),
                        ),
                )
            })
            .when(map.tab == Tab::Nearby, |d| {
                d.child(field(&self.around, "Around"))
                    .child(
                        wide(size::MAP_NUMBER)
                            .child(Dropdown::new(&self.jumps).accessibility_label("Jumps Around")),
                    )
                    .child(self.nearby_views(cx))
            })
            .child(self.follow_options(cx))
            .child(
                self.option("legend", "Legend", map.settings.legend, |s, on| {
                    s.legend = on
                }),
            )
            .child(HelpIcon::new("keys", KEYS))
            .child(
                options_button(open).on_click(cx.listener(move |view, _, _, cx| {
                    let set: Set = |s, on| s.options_open = on;
                    (view.state).update(cx, |map, cx| map.set_option(set, !open, cx));
                })),
            )
    }

    fn option(&self, id: &'static str, label: &'static str, on: bool, set: Set) -> Checkbox {
        let state = self.state.clone();
        Checkbox::new(id)
            .label(label)
            .checked(on)
            .on_change(move |on, _, cx| {
                state.update(cx, |map, cx| map.set_option(set, on, cx));
            })
    }

    /// The parts of the popups, to switch on and off.
    fn intel_options(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let settings = &self.state.read(cx).settings;
        let label = div()
            .flex_none()
            .w(size::MAP_OPTIONS_LABEL)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child("Intel");
        let shared = &self.state.read(cx).shared;
        let chosen = intel_window::chosen(shared, cx);
        let none = intel_window::no_alerts(shared, cx).filter(|_| settings.popups);
        let view = cx.weak_entity();
        // It's what the list has.
        let which = Link::to("to-list", "Which Intel", move |cx| {
            let _ = view.update(cx, |view, cx| {
                view.to_choice = true;
                view.state.update(cx, |map, cx| map.list(true, cx));
                cx.notify();
            });
        })
        .tip(format!(
            "{chosen}, as in the Intel list. Click to choose there."
        ));
        let none = none.map(|(why, can_help)| {
            let why = format!("{why}, so no card opens by itself.");
            row()
                .child(HelpIcon::new("no-popups", why).problem())
                .when(can_help, |d| {
                    d.child(Link::to("to-alerts", "Open Alerts", |cx| {
                        show_screen("Alerts", cx)
                    }))
                })
        });
        let stay = row()
            .flex_none()
            .ml_auto()
            .child(
                div()
                    .text_size(text::DETAIL)
                    .text_color(color(match settings.popups {
                        true => t.text_secondary,
                        false => t.text_disabled_label,
                    }))
                    .child("Card Duration"),
            )
            .child(
                div()
                    .id("stay")
                    .flex_none()
                    .w(size::MAP_NUMBER)
                    .tip("How long cards for new intel stay after the last report")
                    .child(
                        Dropdown::new(&self.stay)
                            .disabled(!settings.popups)
                            .accessibility_label("Card Duration"),
                    ),
            );
        row()
            .child(label)
            .child(
                self.option("popups", "Cards for New Intel", settings.popups, |s, on| {
                    s.popups = on
                }),
            )
            // Apart from the options that aren't about popups.
            .child(row().mr(size::S8).child(which).children(none))
            .child(
                self.option("tags", "Tags and Danger", settings.tags, |s, on| {
                    s.tags = on
                }),
            )
            .child(div().mr(size::S8).child(HelpIcon::new("tags-help", TAGS)))
            .child(
                self.option("pictures", "Pictures", settings.pictures, |s, on| {
                    s.pictures = on
                }),
            )
            .child(self.option(
                "ships",
                "Ships Around Systems",
                settings.ships_around,
                |s, on| s.ships_around = on,
            ))
            .child(stay)
    }

    /// What's shown besides the intel: what's my characters' by the systems'
    /// names, and the Ansiblexes.
    fn show_options(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let map = self.state.read(cx);
        let settings = &map.settings;
        let label = div()
            .flex_none()
            .w(size::MAP_OPTIONS_LABEL)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child("Show");
        let known = &map.shared.logins.read(cx).known;
        let lacks = lacks(settings, known);
        // Alone in its process, the map has no settings.
        let alone = map.shared.status.read(cx).one_window;
        let lacks = lacks.map(|why| {
            row()
                .child(HelpIcon::new("no-icons", why).problem())
                .when(!alone, |d| {
                    d.child(Link::to("to-logins", "Log In on Characters", |cx| {
                        show_screen("EVE Logins", cx)
                    }))
                })
        });
        row()
            .child(label)
            .child(self.option(
                "home-stations",
                Own::Home.label(),
                settings.home_stations,
                |s, on| s.home_stations = on,
            ))
            .child(self.option(
                "portraits",
                "Characters' Portraits",
                settings.portraits,
                |s, on| s.portraits = on,
            ))
            .child(self.option(
                "jump-clones",
                Own::Clone.label(),
                settings.jump_clones,
                |s, on| s.jump_clones = on,
            ))
            .child(
                self.option("assets", Own::Assets.label(), settings.assets, |s, on| {
                    s.assets = on
                }),
            )
            .child(div().mr(size::S8).child(self.bridge_option(cx)))
            .child(
                row()
                    .flex_none()
                    .mr(size::S8)
                    .child(self.option(
                        "timer-flags",
                        "Sovereignty Timers",
                        settings.sovereignty_timers,
                        |s, on| s.sovereignty_timers = on,
                    ))
                    .child(HelpIcon::new("timer-flags-help", TIMERS)),
            )
            .when(map.rows.is_some(), |d| {
                let on = settings.nearby_row_gates;
                let option = self.option("row-gates", "Gates Within a Row", on, |s, on| {
                    s.nearby_row_gates = on
                });
                let says = "Lines between systems the same number of jumps away";
                d.child(
                    (div().id("row-gates-tip").flex_none())
                        .tip(says)
                        .child(option),
                )
            })
            .children(lacks)
    }

    /// The field for which places the systems' menus list.
    fn show_kinds(&self, cx: &mut Context<Self>) {
        let left_out = self.state.read(cx).settings.left_out_places.clone();
        let on = |kind: &str| !kinds::is_out(&left_out, kind);
        let line = |label: &'static str, kinds: &[&str], inset| {
            CheckItem::Line(CheckLine {
                label: label.into(),
                icon: None,
                partly: kinds.iter().any(|kind| on(kind)),
                inset,
                on: kinds.iter().all(|kind| on(kind)),
                count: 0,
                ..CheckLine::default()
            })
        };
        let lines = kind_lines()
            .into_iter()
            .map(|(label, kinds, inset)| line(label, kinds, inset));
        let foot = Foot {
            notes: vec!["Where your characters have something is always listed.".into()],
            ..Foot::default()
        };
        self.kinds.update(cx, |list, cx| {
            list.set(kinds::says(&left_out), lines.collect(), foot, cx)
        });
    }

    fn kind_checked(&self, checked: Checked, cx: &mut Context<Self>) {
        let of = |line: usize| kind_lines()[line].1.to_vec();
        self.state.update(cx, |map, cx| match checked {
            Checked::All(on) => map.list_places(kinds::all().collect(), on, cx),
            Checked::Switch(line, on) => map.list_places(of(line), on, cx),
            Checked::Only(line) => {
                map.list_places(kinds::all().collect(), false, cx);
                map.list_places(of(line), true, cx);
            }
            Checked::Open(_) | Checked::Bell(_) => {}
            Checked::Link => {}
        });
    }

    /// Which places are listed under Set Destination and Add Waypoint.
    fn place_options(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let shared = &self.state.read(cx).shared;
        let lacks = lacks_search(&shared.logins.read(cx).known);
        // Alone in its process, the map has no settings.
        let alone = shared.status.read(cx).one_window;
        let lacks = lacks.map(|why| {
            let link = Link::to("search-logins", "Log In on Characters", |cx| {
                show_screen("EVE Logins", cx)
            });
            row()
                .child(HelpIcon::new("no-search", why).problem())
                .children((!alone).then_some(link))
        });
        row()
            .child(
                div()
                    .flex_none()
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child("Places in Menus"),
            )
            .child(div().w(size::CHECK_LIST).child(self.kinds.clone()))
            .children(lacks)
    }

    /// Whether Ansiblexes are lines on the map: only a login that finds
    /// structures knows any.
    fn bridge_option(&self, cx: &Context<Self>) -> impl IntoElement {
        let map = self.state.read(cx);
        let known = &map.shared.logins.read(cx).known;
        // Until that's known, it's as it was left.
        let able = *known == Known::Unread || !structures::able(known.logins()).is_empty();
        let on = map.settings.ansiblex_routes && able;
        let read = map.shared.structures.read(cx).bridges().read;
        let says = bridges_say(known, read.map(|at| now() - at));
        let option = div().id("ansiblex-tip").flex_none().tip(says).child(
            self.option("ansiblex-routes", "Ansiblex Routes", on, |s, on| {
                s.ansiblex_routes = on
            })
            .disabled(!able),
        );
        row()
            .flex_none()
            .child(option)
            .child(HelpIcon::new("ansiblex-help", ANSIBLEXES))
    }

    /// Keeps in `at` where its parent is drawn, from the map's corner.
    /// What keeps off it is drawn again when that changes.
    fn measured(&self, at: &Rc<Cell<Option<Area>>>, cx: &Context<Self>) -> impl IntoElement {
        let (view, at) = (cx.entity_id(), at.clone());
        let lens = self.state.read(cx).lens.clone();
        let measure = move |bounds: gpui::Bounds<Pixels>, _: &mut Window, cx: &mut gpui::App| {
            let (x, y) = lens.borrow().origin;
            let corner = |p: Point<Pixels>| (f32::from(p.x) - x, f32::from(p.y) - y);
            let area = (corner(bounds.origin), corner(bounds.bottom_right()));
            if at.replace(Some(area)) != Some(area) {
                cx.defer(move |cx| cx.notify(view));
            }
        };
        (gpui::canvas(measure, |_, _, _, _| {}).absolute())
            .size_full()
            .top_0()
            .left_0()
    }

    fn legend(&self, t: &Tokens, cx: &Context<Self>) -> Option<Div> {
        let map = self.state.read(cx);
        let wanted = map.settings.legend;
        let entry = |swatch: Div, label: String| {
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .child(swatch)
                .child(
                    div()
                        .min_w_0()
                        .child(Truncated::new(format!("legend-{label}"), label)),
                )
        };
        let said = map.painted.legend.iter();
        let mut entries: Vec<(gpui::Hsla, String)> = said
            .map(|(ink, label)| (color(Rgb(*ink)), label.clone()))
            .collect();
        let hollow = map.painted.hollow.legend.as_ref();
        let colors = !entries.is_empty() || hollow.is_some();
        // Without it, what's missing is still said.
        entries.retain(|_| wanted);
        let hollow = hollow.filter(|_| wanted);
        let hollow = hollow.map(|(ink, label)| {
            let ring = swatch(gpui::transparent_black()).border(size::MAP_RING);
            entry(ring.border_color(color(Rgb(*ink))), label.clone())
        });
        let lit = (wanted && map.lights_fights()).then(|| {
            let band = swatch(color(canvas::fight_fill(t)));
            entry(band, "Constellation of a running fight".into())
        });
        let mut intel = Vec::new();
        if wanted && !map.intel.is_empty() {
            let age = |age| color(Rgb(age_color(age)));
            intel.push((glow(age(Age::New), true), "Intel, last minute"));
            intel.push((glow(age(Age::Recent), true), "Intel, last 5 minutes"));
            intel.push((glow(age(Age::Old), false), "Older intel"));
            if !map.shows_regions() {
                intel.push((glow(color(t.positive), false), "Reported clear"));
            }
        }
        let drawn = wanted && map.settings.ships_around && !map.shows_regions() && {
            let lens = map.lens.borrow();
            canvas::has_ships(lens.camera(&map.chart).gap(&map.chart))
        };
        // Those of the whole chart: it stays as it is while the map moves.
        let there = map.intel.iter().filter(|_| drawn);
        let there = there.filter(|(system, _)| map.chart.node(**system).is_some());
        let there: Vec<&[ships::Ship]> = there.map(|(_, intel)| &intel.ships[..]).collect();
        let friends = there.iter().any(|ships| ships.iter().any(|s| s.friend));
        let (ships, left) = ships::named(there.into_iter());
        let missing = match (map.mode, colors) {
            (_, true) => None,
            (Mode::Timers, _) => map.no_timers(cx).or(Some("No sovereignty timers here")),
            (Mode::JumpRange, _) => Some("Type a system to jump from"),
            (Mode::Mining, _) if map.sites.is_empty() => Some("No mining sites known yet"),
            (Mode::Mining, _) => Some("No such sites known here"),
            (Mode::Sovereignty, _) if map.status.holders.is_some() => Some("Nobody holds these"),
            _ if map.is_waiting() && map.timer.is_asking() => Some("Asking EVE's servers…"),
            _ if map.is_waiting() => Some("EVE's servers don't answer. Trying again soon."),
            _ => None,
        };
        // Alone in its process, the map has no settings.
        let alone = map.shared.status.read(cx).one_window;
        let to_sources = map.mode == Mode::Mining && map.sites.is_empty() && !alone;
        let to_sources = to_sources.then(|| {
            let link = Link::to("to-sources", "Open Mining Settings", |cx| {
                show_screen("Mining", cx)
            })
            .tip("The Mining tab of the settings: where the sites to mine come from");
            div().flex().occlude().child(link)
        });
        // Those on the chart; all of New Eden from afar has none.
        let is_stub = |s: usize| map.chart.stubs.iter().any(|stub| stub.outside == s);
        let on_chart = |&s: &usize| map.chart.node(s).is_some() || is_stub(s);
        // The player's own Local only ever tells of hostiles.
        let eyes: Vec<(Eye, &str)> = match map.sights.keys().any(on_chart) {
            true => [Eye::Empty, Eye::Hostiles, Eye::Unknown]
                .map(|eye| (eye, eyes::eye_label(eye)))
                .to_vec(),
            false => vec![(Eye::Hostiles, "Hostiles in Local")],
        };
        let eyes = eyes.into_iter().map(|(eye, label)| {
            let drawn = div().flex_none().size(size::ICON);
            let drawn = drawn.child(eyes::drawn(eye, t).size_full());
            entry(drawn, label.into())
        });
        let eyes: Vec<Div> = eyes.collect();
        let eyed = map.eyes.keys().any(on_chart);
        let eyed = eyed
            && !map.shows_regions()
            && (map.chart.kind != Kind::NewEden || {
                let lens = map.lens.borrow();
                canvas::is_close(lens.camera(&map.chart).gap(&map.chart))
            });
        let eyes = (wanted && eyed).then(|| column(size::S2).children(eyes));
        let gap = map.lens.borrow().camera(&map.chart).gap(&map.chart);
        let close = canvas::is_close(gap);
        let on_chart = |own: &Own| {
            let mut there = map
                .own
                .iter()
                .filter(|(_, icons)| icons.iter().any(|(icon, _)| icon == own));
            there.any(|(system, _)| map.chart.node(*system).is_some())
        };
        let regions = map.shows_regions();
        let own = Own::ALL.into_iter();
        let own = own.filter(|own| wanted && on_chart(own));
        let own = own.map(|own| {
            let drawn = div().flex_none().size(size::ICON);
            let drawn = drawn.child(own.drawn(t).size_full());
            (own, entry(drawn, own.label().into()))
        });
        let mut own: Vec<(Own, Div)> = own.collect();
        // Their portraits speak for themselves, unless there's a sign instead.
        let who = !regions
            && !close
            && canvas::shares_plates(map.chart.kind, gap)
            && map.settings.portraits
            && (map.shared.intel.read(cx).positions.iter())
                .any(|(_, system)| map.chart.node(*system).is_some());
        if wanted && (who || (regions && self.shows_pilot())) {
            let sign = gpui::svg().data(own::PILOT.1).text_color(color(t.primary));
            let sign = div().flex_none().size(size::ICON).child(sign.size_full());
            // After the home stations, as in the options.
            let at = own.iter().take_while(|(own, _)| *own == Own::Home).count();
            own.insert(at, (Own::Home, entry(sign, "Characters".into())));
        }
        let mut own: Vec<Div> = own.into_iter().map(|(_, entry)| entry).collect();
        let mut holes = map.shared.intel.read(cx).wormholes_there();
        if wanted && holes.any(|(s, _)| map.chart.node(s).is_some() || is_stub(s)) {
            let sign = icons::wormhole().size(size::ICON);
            let sign = sign.text_color(color(Rgb(colors::WORMHOLE)));
            let sign = div().flex_none().size(size::ICON).child(sign);
            own.push(entry(sign, "Wormhole".into()));
        }
        let flags = map.flagged();
        let flags = flags
            .iter()
            .filter(|(s, _)| wanted && map.chart.node(**s).is_some());
        let flags: HashSet<(bool, bool)> = flags
            .map(|(_, c)| (matches!(c.inside, Inside::Runs(_)), c.inside.is_near()))
            .collect();
        for (runs, near, label) in [
            (true, true, colors::RUNS_SAID),
            (false, true, colors::SOON_SAID),
            (false, false, colors::LATER_SAID),
        ] {
            // From afar all of New Eden has none.
            if flags.contains(&(runs, near))
                && !regions
                && (close || map.chart.kind != Kind::NewEden)
            {
                let sign = gpui::svg().data(canvas::FLAG[usize::from(runs)].1);
                let ink = if near {
                    Rgb(colors::CONTESTED)
                } else {
                    t.text_secondary
                };
                let sign = sign.text_color(color(ink)).size_full();
                let sign = div().flex_none().size(size::ICON).child(sign);
                own.push(entry(sign, label.into()));
            }
        }
        let nothing = entries.is_empty() && hollow.is_none() && intel.is_empty();
        if nothing && eyes.is_none() && own.is_empty() && missing.is_none() {
            self.legend_at.measured.set(None);
            return None;
        }
        // Holders may share a colour: it's there once, with all of them.
        let mut last = None;
        let systems = column(size::S2)
            .max_w_full()
            .children(entries.drain(..).map(|(ink, label)| {
                let again = last.replace(ink) == Some(ink);
                entry(swatch(ink).when(again, |d| d.invisible()), label)
            }))
            .children(hollow)
            .children(lit)
            .children(missing.map(|said| div().text_color(color(t.text_secondary)).child(said)))
            .children(to_sources)
            .when(colors && !intel.is_empty(), |d| d.child(div().h(size::S4)))
            .children(
                intel
                    .into_iter()
                    .map(|(glow, label)| entry(glow, label.into())),
            );
        let symbol = |ship: ships::Ship, label: &'static str| {
            let drawn = |symbol, ink| symbols::drawn(symbol, color(ink)).absolute();
            let symbol = div()
                .relative()
                .flex_none()
                .size(size::SHIP)
                .child(drawn(symbols::of(ship.class), symbols::ink(ship, t)))
                .when(ship.friend, |d| {
                    d.child(drawn(symbols::PLUS_EDGE, t.map_background))
                        .child(drawn(symbols::PLUS, t.friend))
                });
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .child(symbol)
                .child(label)
        };
        let around = ships.iter().map(|&class| {
            let friend = false;
            symbol(ships::Ship { friend, class }, symbols::label(class))
        });
        let around: Vec<Div> = around.collect();
        // Once there are some to tell apart.
        let class = Class::Cruiser;
        let sides = friends.then(|| {
            column(size::S2)
                .child(symbol(
                    ships::Ship {
                        friend: false,
                        class,
                    },
                    "Hostile, or not known",
                ))
                .child(symbol(
                    ships::Ship {
                        friend: true,
                        class,
                    },
                    "Friendly",
                ))
        });
        let left = (left > 0).then(|| {
            let ink = color(t.text_secondary);
            div().text_color(ink).child(format!("+{left} more"))
        });
        let beside = match self.beside(cx) {
            Some((wide, false)) => wide,
            _ => 0.0,
        };
        let buttons = size::MAP_BUTTONS + size::S8;
        let room = map.lens.borrow().size.0 - beside - f32::from(size::S8 * 2. + buttons);
        let list = div()
            .absolute()
            .left(size::S8)
            .bottom(size::S8)
            // One column above the other where there's no room for both.
            .max_w(px(room.max(0.0)))
            // They leave it a strip.
            .when(map.shows_regions() || map.rows.is_some(), |d| {
                d.max_w(px(regions::LEGEND))
            })
            .flex()
            .flex_wrap()
            .items_end()
            .gap(size::S16)
            .p(size::S8)
            .bg(color(t.map_background).opacity(0.8))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(systems)
            .children(eyes)
            .when(!own.is_empty(), |d| d.child(column(size::S2).children(own)))
            .when(!ships.is_empty(), |d| {
                d.child(column(size::S2).children(around).children(left))
                    .children(sides)
            })
            .child(self.measured(&self.legend_at.measured, cx));
        Some(list)
    }

    /// Where the one chosen beside Follow is, and all of the chart: at the bottom right, left
    /// of the list.
    fn buttons(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let map = self.state.read(cx);
        let lost = map.lost(map.whom(), cx);
        let label = match map.current(cx) {
            Some((name, _)) if lost.is_none() => format!("Focus Current Location: {name}"),
            _ => "Focus Current Location".into(),
        };
        let said = match &lost {
            Some(why) => format!("{label}: {why}"),
            None => format!("{label} (Enter)"),
        };
        let press = |f: fn(&mut Self, &mut Context<Self>)| {
            cx.listener(move |view: &mut Self, ev: &gpui::ClickEvent, window, cx| {
                // The map's keys go on working after a click.
                if !matches!(ev, gpui::ClickEvent::Keyboard(_)) {
                    window.focus(&view.focus, cx);
                }
                f(view, cx)
            })
        };
        let focus = Button::icon_only("focus", icons::focus(), label)
            .bare()
            .disabled(lost.is_some())
            .tip(said)
            .on_click(press(Self::focus_current));
        let map = self.state.read(cx);
        let fit_says = match map.shows_regions() {
            true => "Fit to Window: all regions are in view",
            false => "Fit to Window (Space or 0)",
        };
        let fit = Button::icon_only("fit", icons::fit(), "Fit to Window")
            .bare()
            .disabled(map.shows_regions())
            .tip(fit_says)
            .on_click(press(Self::fit));
        let (_, h) = self.state.read(cx).lens.borrow().size;
        let high = f32::from(size::MAP_BUTTONS + size::S8 * 2.);
        let low = |((_, _), (_, bottom)): Area| bottom > h - high;
        let right = match self.beside(cx) {
            Some((wide, false)) if self.list_at.get().is_some_and(low) => px(wide),
            _ => size::S8,
        };
        div()
            .absolute()
            .right(right)
            .bottom(size::S8)
            .w(size::MAP_BUTTONS)
            .flex()
            .gap(size::S8)
            .occlude()
            .on_scroll(cx.listener(Self::wheel))
            // What's behind would make them hard to tell.
            .bg(color(t.map_background).opacity(0.8))
            .child(focus)
            .child(fit)
            .child(self.measured(&self.buttons_at, cx))
    }

    /// What the list takes of the map's width, and whether that's at the
    /// left: it's on the button's side.
    fn beside(&self, cx: &gpui::App) -> Option<(f32, bool)> {
        let opens = self.list_opens(cx)?;
        Some((f32::from(size::MAP_HISTORY + size::S8 * 2.), opens.on_left))
    }

    /// Where the list is: nothing that says something goes under it.
    fn covered(&self, (w, h): XY, cx: &gpui::App) -> Option<Area> {
        let side = match self.beside(cx)? {
            (wide, true) => ((0.0, 0.0), (wide, h)),
            (wide, false) => ((w - wide, 0.0), (w, h)),
        };
        Some(self.list_at.get().unwrap_or(side))
    }

    /// Where the button that lists the intel is, from the map's corner, as
    /// it was dropped last.
    fn feed_place(&self, cx: &gpui::App) -> XY {
        let map = self.state.read(cx);
        let at = map.settings.feed_at.unwrap_or(feed::HOME);
        let blocked: Vec<Area> = (self.legend_at.get().into_iter())
            .chain(self.buttons_at.get())
            .collect();
        feed::place(at, map.lens.borrow().size, &blocked)
    }

    /// What it covers, which names and cards keep off.
    fn feed_area(&self, cx: &gpui::App) -> Area {
        feed::drawn(self.feed_place(cx))
    }

    /// Where the list opens, if it's open: by the button, and above the
    /// legend when it's on the legend's side.
    fn list_opens(&self, cx: &gpui::App) -> Option<feed::Opens> {
        let map = self.state.read(cx);
        if !map.listing {
            return None;
        }
        let size = map.lens.borrow().size;
        let (at, wide) = (self.feed_place(cx), f32::from(size::MAP_HISTORY));
        let opens = feed::opens(at, size, wide, size.1);
        let legend = self.legend_shown().filter(|_| opens.on_left && opens.down);
        Some(match legend {
            Some(((_, top), _)) => feed::opens(at, size, wide, top - f32::from(size::S4)),
            None => opens,
        })
    }

    /// The intel. It's as high as it is, as long as there's room.
    fn intel_list(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Div> {
        let (list, _) = self.list.as_ref()?;
        let list = div()
            .flex()
            .flex_col()
            .min_h_0()
            .w(size::MAP_HISTORY)
            .occlude()
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_field))
            .child(list.clone())
            .child(self.measured(&self.list_at, cx));
        Some(list)
    }

    /// The popups to show now: of the system pointed at, and of those
    /// with new intel, as long as there's room.
    fn open_popups(&mut self, cx: &gpui::App) -> (Vec<Open>, Vec<usize>) {
        let map = self.state.read(cx);
        if map.is_away() {
            return Default::default();
        }
        // What they read of the lens, before it's taken to move: the list,
        // and the button that lists the intel.
        let list = self.covered(map.lens.borrow().size, cx);
        let (feed, timers) = (self.feed_area(cx), self.timers_cover(cx));
        let mut lens = map.lens.borrow_mut();
        lens.go(&map.chart, map.rows.as_deref());
        let (w, h) = lens.size;
        if w <= 0.0 {
            return Default::default();
        }
        let camera = lens.settled(&map.chart);
        let gap = camera.gap(&map.chart);
        let at = |system: usize| {
            let at = map.goes_to(system)?;
            Some(camera.to_screen(at, w, h))
        };
        // The list, and the card of the system picked: no popup for that
        // one.
        let mut covered: Vec<Area> = list.into_iter().chain(timers).collect();
        covered.extend(self.card.map(|card| card.area));
        // Nor for the one whose menu is open, which it would be under.
        let menu_of = self.menu_of.map(|(system, _)| system);
        let fits = |system: &usize| {
            Some(*system) != map.picked && Some(*system) != menu_of && map.has_news(*system)
        };
        let pointed = asks_for_popup(self.hovered, self.own).filter(fits);
        let jumps = &map.shared.intel.read(cx).jumps;
        let now = now();
        let mut new: Vec<(u32, i64, usize)> = Vec::new();
        let mut could: Vec<usize> = Vec::new();
        if canvas::is_close(gap) {
            let near = |system| jumps.get(system).copied().unwrap_or(u32::MAX);
            let theirs = (map.intel.iter())
                .filter(|(system, _)| map.opens_popup(**system, now, cx) && fits(system));
            let seen = |p| contains(((0.0, 0.0), (w, h)), p);
            let in_sight = |system| {
                at(system).is_some_and(|p| seen(p) && !covered.iter().any(|&c| contains(c, p)))
            };
            new = (theirs.clone().map(|(s, intel)| (near(s), -intel.time, *s)))
                .filter(|&(_, _, system)| in_sight(system))
                .collect();
            new.sort_unstable();
            could = new.iter().map(|n| n.2).collect();
            if map.rows.is_some() {
                // The way to one that isn't in sight is lit too: the map was
                // moved off it, or the list or a card is over it.
                let off = |s: &usize| at(*s).is_some() && !in_sight(*s);
                could.extend(theirs.map(|(s, _)| *s).filter(off));
            }
            new.truncate(POPUPS);
            // That one is open already.
            new.retain(|n| Some(n.2) != pointed);
        }
        // After a jump there may be better places.
        let stay = self.popups.iter().filter(|_| !self.anew);
        let before: HashMap<usize, Spot> = stay.map(|p| (p.system, p.spot)).collect();
        // Those there stay where they are, and the others go around them.
        let mut systems: Vec<usize> = pointed.into_iter().chain(new.iter().map(|n| n.2)).collect();
        systems.sort_by_key(|system| !before.contains_key(system));
        let mine = map.shared.intel.read(cx);
        let matter = map
            .intel
            .keys()
            .chain(mine.positions.iter().map(|(_, s)| s));
        let ways = systems.iter().copied().chain(map.picked);
        let ways = map.way_places(ways).into_iter();
        let ways = ways.map(|at| camera.to_screen(at, w, h));
        let matter = matter.filter_map(|&s| at(s)).chain(ways);
        let matter: Vec<XY> = matter.collect();
        // What a popup nobody asked for never hides: what's going on
        // elsewhere, and my characters.
        let fresh = map.intel.iter().filter(|(_, i)| i.is_fresh(now));
        let around = |s: usize, reach: f32| {
            let (x, y) = at(s)?;
            Some((s, ((x - reach, y - reach), (x + reach, y + reach))))
        };
        let keep: Vec<(usize, Area)> = (fresh.map(|(s, _)| s))
            .chain(mine.positions.iter().map(|(_, s)| s))
            .filter_map(|&s| around(s, REACH.max(map.radius_of(s, gap))))
            .collect();
        // Nor what marks the others that have a popup, and the one picked.
        let has_ships = |system: usize| {
            map.settings.ships_around
                && (map.intel.get(&system)).is_some_and(|i| !i.ships.is_empty())
        };
        let marked = systems.iter().copied().chain(self.card.map(|c| c.system));
        let marks: Vec<(usize, Area)> = marked
            .filter_map(|s| {
                around(
                    s,
                    canvas::clearance(map.radius_of(s, gap), gap, has_ships(s)),
                )
            })
            .collect();
        let pilots = map.shared.pilots.read(cx);
        let who = map.shared.standings.read(cx).known();
        // The watchers' too.
        let flown = map.shared.sources.read(cx).flown.clone();
        let mut open: Vec<Open> = Vec::new();
        let mut add = |system: usize, room: &Room, open: &mut Vec<Open>| -> bool {
            let Some(at) = at(system) else { return false };
            let held = self.held.as_ref().filter(|(s, _)| *s == system);
            let popup = held.map(|(_, popup)| popup.clone()).unwrap_or_else(|| {
                let found = map.known.get(&system).map_or(&[][..], Vec::as_slice);
                let types = crate::eve_data::types();
                let stats = |id| pilots.stats(id);
                let mut popup = Popup::new(found, IN_POPUP, types, &who, stats);
                popup.hint(&flown);
                Rc::new(popup)
            });
            let aside = canvas::aside(map.radius_of(system, gap), gap, has_ships(system));
            let watched = map.eyes.contains_key(&system);
            let (wide, high) = (
                popup::width(&popup, watched),
                popup::height(
                    &popup,
                    watched,
                    map.bridge_of(system).is_some(),
                    popup::tells_wormhole(map.shared.intel.read(cx).wormhole(system), &popup),
                ),
            );
            let size = (wide.into(), high.into());
            let Some((spot, area)) = place(at, aside, size, before.get(&system).copied(), room)
            else {
                return false;
            };
            let pointed = Some(system) == pointed;
            if pointed {
                self.system_at = at;
            }
            open.push(Open {
                system,
                spot,
                area,
                popup,
                pointed,
                left: match map.popup_since(system, now, cx) {
                    Some(since) if !pointed => left(now - since, map.popups_stay()),
                    _ => 1.0,
                },
            });
            true
        };
        for system in systems {
            let mut taken: Vec<Area> = open.iter().map(|p| p.area).collect();
            taken.extend(&covered);
            let is_pointed = Some(system) == pointed;
            if !is_pointed {
                let others = keep.iter().chain(&marks).filter(|(s, _)| *s != system);
                taken.extend(others.map(|&(_, area)| area));
                taken.extend(self.legend_at.get());
            }
            taken.extend(self.buttons_at.get());
            taken.push(feed);
            if let (false, false, Some((x, y))) =
                (is_pointed, before.contains_key(&system), self.pointer)
            {
                // Not under the pointer, about to click something else.
                taken.push(((x - REACH, y - REACH), (x + REACH, y + REACH)));
            }
            let room = |taken| Room {
                size: (w, h),
                taken,
                systems: &matter,
                under: map.rows.is_some(),
            };
            let done = add(system, &room(&taken), &mut open);
            if is_pointed && !done {
                // What's asked for goes over what isn't.
                let mut alone = Vec::new();
                let beside = covered.iter().copied().chain(self.buttons_at.get());
                let beside = beside.chain([feed]);
                let beside: Vec<Area> = beside.collect();
                if add(system, &room(&beside), &mut alone) || add(system, &room(&[]), &mut alone) {
                    let over = alone[0].area;
                    open.retain(|p| !crate::map::popup::overlaps(p.area, over));
                    open.append(&mut alone);
                }
            }
        }
        could.retain(|&system| !open.iter().any(|p| p.system == system));
        (open, could)
    }

    /// Draw again soon while a popup fades: the map's own clock is too slow
    /// for it.
    fn draw_soon(&mut self, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let now = now();
        let fade = |p: &Open| {
            let since = map.popup_since(p.system, now, cx)?;
            Some(steps_in(now - since, map.popups_stay()))
        };
        let soon = self.popups.iter().filter_map(fade).min();
        self.soon = soon.map(|secs| {
            cx.spawn(async move |view, cx| {
                let soon = Duration::from_secs(secs.unsigned_abs());
                cx.background_executor().timer(soon).await;
                let _ = view.update(cx, |_, cx| cx.notify());
            })
        });
    }

    /// Draw the popups.
    fn popups(&self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let state = self.state.clone();
        let dragged = self.drag.as_ref().is_some_and(|d| !d.is_click());
        let mut drawn = Vec::new();
        for open in &self.popups {
            let system = open.system;
            let map = state.read(cx);
            let head = map.head(system, cx);
            let popup = open.popup.clone();
            let (x, y) = map.along(system, open.area).0;
            let view = cx.weak_entity();
            let close = move |_: &mut Window, cx: &mut gpui::App| {
                let _ = view.update(cx, |view, cx| view.close_popups(vec![system], cx));
            };
            let inside = state.update(cx, |map, cx| {
                map.with_look(t, false, cx, |look, cx| {
                    popup::popup(&head, &popup, look, close, window, cx)
                })
            });
            let place = div().absolute().left(px(x)).top(px(y));
            let place = place.opacity(open.left).child(
                div()
                    .id(("popup", system))
                    // The map is dragged under the pointer, whatever
                    // comes by.
                    .when(!dragged, |d| d.occlude())
                    .on_hover(cx.listener(move |view, over: &bool, window, cx| {
                        view.enter_popup(system, *over, window, cx)
                    }))
                    .on_scroll(cx.listener(Self::wheel))
                    .child(inside),
            );
            drawn.push(place);
        }
        drawn
    }

    /// Have what isn't known of the pilots shown looked up.
    /// `card`: what the card of the system picked has, now and before.
    fn look_up_pilots(&self, card: &[&Popup], window: &Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let side = (f32::from(size::POPUP_PICTURE) * window.scale_factor()).round() as u32;
        let open = self.popups.iter().map(|p| (&*p.popup, p.pointed));
        let shown: Vec<(&Popup, bool)> = card.iter().map(|&c| (c, true)).chain(open).collect();
        let pilots = &map.shared.pilots;
        // Whoever looks at a friend wants their tags as well.
        let friends: Vec<u64> = card
            .iter()
            .flat_map(|c| c.friends.iter().copied())
            .collect();
        let missing = (pilots.read(cx)).missing(Viewer::Map, &shown, &friends, &map.settings, side);
        if let Some(missing) = missing {
            let pilots = pilots.clone();
            cx.defer(move |cx| pilots.update(cx, |p, cx| p.want(Viewer::Map, missing, cx)));
        }
    }

    /// The portraits of my characters on the map, if they're wanted.
    fn look_up_faces(&mut self, window: &Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let shared = map.shared.clone();
        self.faces.clear();
        if !map.settings.portraits {
            shared.pilots.update(cx, |p, _| p.close(Viewer::MapFaces));
            return;
        }
        let positions = shared.intel.read(cx).positions.clone();
        let logins = shared.logins.read(cx).known.logins();
        let id = |name: &str| logins.iter().find(|l| l.name == name).map(|l| l.id);
        let side = (canvas::FACE * window.scale_factor()).round() as u32;
        let pilots = shared.pilots.read(cx);
        let mut pictures = Vec::new();
        for (system, names) in own::there(&positions) {
            let face = |name: &&str| {
                let picture = Picture::Pilot(id(name)?);
                pictures.push((picture, side));
                match pilots.drawn(picture, side) {
                    Drawn::There(face) => Some(face),
                    _ => None,
                }
            };
            self.faces.insert(system, names.iter().map(face).collect());
        }
        pictures.sort_by_key(|(picture, _)| format!("{picture:?}"));
        if let Some(missing) = pilots.missing_pictures(Viewer::MapFaces, pictures) {
            let pilots = shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(Viewer::MapFaces, cx);
                    p.want(Viewer::MapFaces, missing, cx);
                })
            });
        }
    }

    /// The pictures of what's mined at the sites, if they're wanted.
    fn look_up_ores(&mut self, window: &Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let shared = map.shared.clone();
        self.ores.clear();
        if map.mode != Mode::Mining || !map.settings.pictures {
            shared.pilots.update(cx, |p, _| p.close(Viewer::MapOres));
            return;
        }
        let side = |side: f32| (side * window.scale_factor()).round() as u32;
        // The card's first, then what the map has most.
        let card = map.picked.and_then(|picked| map.sites.get(&picked));
        let contents = crate::eve_data::contents();
        let card = card.into_iter().flatten().flat_map(|site| {
            let full = site.holds.as_deref().map(ores).unwrap_or_default();
            let mined = site.ores.iter().map(|id| contents.mined_for(*id));
            let own = site.ores.first().copied().into_iter();
            own.chain(mined).chain(full).collect::<Vec<u32>>()
        });
        let mut pictures: Vec<(Picture, u32)> = Vec::new();
        for ore in card {
            let picture = (Picture::Ore(ore), side(size::POPUP_PICTURE.into()));
            if !pictures.contains(&picture) {
                pictures.push(picture);
            }
        }
        let filter = map.settings.sites;
        let sites = map.sites.values().flatten();
        let sites = sites.filter(|site| filter.takes(site.kind));
        let mut count: HashMap<u32, usize> = HashMap::new();
        for ore in sites.filter_map(|site| site.ores.first()) {
            *count.entry(*ore).or_default() += 1;
        }
        let mut ores: Vec<(usize, u32)> = count.into_iter().map(|(ore, n)| (n, ore)).collect();
        ores.sort_unstable_by(|a, b| b.cmp(a));
        let pilots = shared.pilots.read(cx);
        for (_, ore) in ores {
            let picture = Picture::Ore(ore);
            pictures.push((picture, side(canvas::FACE)));
            if let Drawn::There(there) = pilots.drawn(picture, side(canvas::FACE)) {
                self.ores.insert(ore, there);
            }
        }
        if let Some(missing) = pilots.missing_pictures(Viewer::MapOres, pictures) {
            let pilots = shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(Viewer::MapOres, cx);
                    p.want(Viewer::MapOres, missing, cx);
                })
            });
        }
    }

    /// The logos of who holds the systems in sight, once there's room for
    /// them in the circles and if pictures are wanted.
    fn look_up_holders(&mut self, window: &Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let shared = map.shared.clone();
        (self.logos, self.with_logo) = Default::default();
        let lens = map.lens.borrow();
        let (w, h) = lens.size;
        let camera = lens.camera(&map.chart);
        drop(lens);
        let gap = camera.gap(&map.chart);
        let room = canvas::shows_inside(gap);
        if map.mode != Mode::Sovereignty || !map.settings.pictures || !room {
            shared.pilots.update(cx, |p, _| p.close(Viewer::MapHolders));
            return;
        }
        let near = canvas::reach(
            Bounds::from_corners(Point::default(), point(px(w), px(h))),
            gap,
        );
        let held = map.chart.nodes.iter().filter(|node| {
            let (x, y) = camera.to_screen(node.at, w, h);
            near.contains(&point(px(x), px(y)))
        });
        let holders = held.filter_map(|node| match map.painted.inside(node.system)? {
            Inside::Holder(holder) => Some(holder),
            Inside::Count(_) | Inside::Starts(_) | Inside::Runs(_) => None,
        });
        // In one order, or they'd be asked for again.
        let holders: BTreeSet<Holder> = holders.collect();
        let scale = window.scale_factor();
        let logo = |holder, size: usize| {
            let side = (canvas::LOGOS[size] * scale).round() as u32;
            let (look, id) = match holder {
                Holder::Alliance(id) => (Look::Alliance, id),
                // Factions have theirs among the corporations'.
                Holder::Faction(id) => (Look::Corporation, id),
            };
            let picture = match look {
                _ if side > pictures::SIDE => Picture::Large(look, id),
                Look::Alliance => Picture::Alliance(id),
                _ => Picture::Corporation(id),
            };
            (picture, side)
        };
        let size = canvas::logo(gap);
        // Until it's there in this size, it's shown in another: the nearest.
        let mut others: Vec<usize> = (0..canvas::LOGOS.len()).filter(|&s| s != size).collect();
        others.sort_by_key(|s| s.abs_diff(size));
        let pilots = shared.pilots.read(cx);
        let mut pictures = Vec::new();
        for holder in holders {
            let (picture, side) = logo(holder, size);
            pictures.push((picture, side));
            let drawn = pilots.drawn(picture, side);
            // The large one can't be had: the small one beats none.
            if matches!((drawn, picture), (Drawn::Nothing, Picture::Large(..))) {
                pictures.push(logo(holder, 0));
            }
            let sizes = std::iter::once(&size).chain(&others);
            let mut has_none = false;
            let there = sizes.into_iter().find_map(|&size| {
                let (picture, side) = logo(holder, size);
                match pilots.drawn(picture, side) {
                    Drawn::There(logo) => Some(logo),
                    Drawn::Nothing => {
                        has_none = true;
                        None
                    }
                    Drawn::Waiting => None,
                }
            });
            // Without one in any size, it has its name, also while another
            // size is asked for.
            if there.is_some() || !has_none {
                self.with_logo.insert(holder);
            }
            if let Some(logo) = there {
                self.logos.insert(holder, logo);
            }
        }
        if let Some(missing) = pilots.missing_pictures(Viewer::MapHolders, pictures) {
            let pilots = shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(Viewer::MapHolders, cx);
                    p.want(Viewer::MapHolders, missing, cx);
                })
            });
        }
    }

    /// What the plate with a line to `system` tells of: whose, and where; of
    /// several systems a line each.
    fn plate_says(&self, system: usize, cx: &gpui::App) -> String {
        let map = self.state.read(cx);
        let mut there = own::there(&map.shared.intel.read(cx).positions);
        if !map.settings.portraits {
            there.clear();
        }
        let who = |system: usize| there.get(&system).map_or(&[][..], Vec::as_slice);
        let name = |system: usize| map.data.systems[system].name.as_str();
        let lens = map.lens.borrow();
        if let several @ [_, _, ..] = lens.on_plate(system) {
            let line = |&system: &usize| {
                let own = map.own.get(&system).map_or(&[][..], Vec::as_slice);
                own::in_a_line(name(system), who(system), own)
            };
            return own::of_several(several.iter().map(line).collect());
        }
        let places = map.shared.places.read(cx).known.clone();
        let own = own::wanted(&map.settings);
        let own = own.iter().map(|own| own.says(places.known_in(system)));
        let lines = [name(system).to_string(), who(system).join(", ")];
        let lines = lines.into_iter().chain(own).filter(|said| !said.is_empty());
        lines.collect::<Vec<_>>().join("\n")
    }

    /// What the pointer is on by a system's name, in words.
    fn own_tip(&self, t: &Tokens, cx: &gpui::App) -> Option<Stateful<Div>> {
        let (system, shown, (from, to)) = self.own.filter(|_| self.drag.is_none())?;
        let map = self.state.read(cx);
        // Alone in its process, the map has no Assets.
        let alone = map.shared.status.read(cx).one_window;
        let leads = matches!(shown, Shown::Own(Own::Assets)) && !alone;
        let id = map.data.systems[system].id;
        let says = match shown {
            Shown::Own(own) => {
                let places = map.shared.places.read(cx).known.clone();
                let says = own.says(places.known_in(system));
                match leads {
                    true => format!("{says}\nClick to show them in Assets."),
                    false => says,
                }
            }
            Shown::Faces => {
                let main = map.main(cx).map(|(name, _)| name);
                let positions = &map.shared.intel.read(cx).positions;
                let there = own::there(positions);
                let name = |name: &&str| match Some(*name) == main.as_deref() {
                    true => format!("{name} (your main)"),
                    false => name.to_string(),
                };
                let names = there.get(&system)?.iter().map(name);
                names.collect::<Vec<_>>().join("\n")
            }
            Shown::Wormhole => {
                let intel = map.shared.intel.read(cx);
                wormhole_says(intel.wormhole(system)?, now())
            }
            Shown::Plate => self.plate_says(system, cx),
            Shown::Site(i) => {
                let site = map.sites.get(&system)?.get(i)?;
                let state = card::state(site, now());
                format!("{}\n{state}\nClick for the system's card.", site.name)
            }
        };
        // The icon again, as this lies over the map's.
        let ore = match shown {
            Shown::Site(i) => {
                let site = map.sites.get(&system)?.get(i)?;
                site.ores
                    .first()
                    .and_then(|ore| self.ores.get(ore))
                    .cloned()
            }
            _ => None,
        };
        let state = self.state.clone();
        let (x, y) = map.lens.borrow().origin;
        let tip = div()
            .id(gpui::SharedString::from(format!(
                "own-{system}-{}",
                shown.index()
            )))
            .absolute()
            .left(px((from.0 - x).round()))
            .top(px((from.1 - y).round()))
            .w(px(to.0 - from.0))
            .h(px(to.1 - from.1))
            .when(leads, |d| {
                // It's only there under the pointer. The icon again, as this
                // lies over the map's.
                let icon = gpui_component::Icon::new(icons::ASSETS).size(px(canvas::EYE));
                d.cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(color(t.hover))
                    .active(|s| s.bg(color(t.pressed)))
                    .child(icon.text_color(color(t.text_strong)))
                    // Not the start of a drag.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, _| {
                        panel_bridge::request(UiRequest::ShowAssets(id));
                    })
            })
            .when_some(ore, |d, ore| {
                d.cursor_pointer()
                    .bg(color(t.hover))
                    .active(|s| s.bg(color(t.pressed)))
                    .child(gpui::img(ore).size_full())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        state.update(cx, |map, cx| map.pick(Some(system), cx));
                    })
            });
        Some(tip.tip(says))
    }

    fn scene(&self, t: &Tokens, window: &Window, cx: &gpui::App) -> Scene {
        let map = self.state.read(cx);
        let (data, mode) = (map.data, map.mode);
        let (status, intel, reach) = (map.status.clone(), map.intel.clone(), map.reach.clone());
        let (sites, filter) = (map.sites.clone(), map.settings.sites);
        let pictured: Rc<Vec<u32>> = Rc::new(self.ores.keys().copied().collect());
        let icons = {
            let (sites, pictured) = (sites.clone(), pictured.clone());
            move |system: usize| {
                let there = sites.get(&system).filter(|_| mode == Mode::Mining);
                there.map_or(Icons::default(), |s| mining::icons(s, filter, &pictured))
            }
        };
        let list = self.covered(map.lens.borrow().size, cx);
        let numbers: Vec<Area> = list.into_iter().chain(self.legend_shown()).collect();
        let numbers = rows::numbers(map, &numbers);
        let now = now();
        let with_logo = self.with_logo.clone();
        let held = (mode == Mode::Sovereignty).then(|| status.clone());
        let logos = with_logo.clone();
        let holder = move |system: usize| {
            let status = held.as_ref()?;
            let holder = status.holders.as_ref()?.get(&system)?;
            let name = || status.names.get(holder).cloned();
            logos.contains(holder).then(name).flatten()
        };
        let (timers, defenders) = (map.timers.clone(), map.defenders.clone());
        let notes = move |system: usize, all: bool| {
            let holder = status.holders.as_ref().and_then(|h| h.get(&system));
            // Its logo says it.
            if mode == Mode::Sovereignty && !all && holder.is_some_and(|h| with_logo.contains(h)) {
                return Vec::new();
            }
            let inputs = Inputs {
                data,
                status: &status,
                intel: &intel,
                reach: reach.as_ref().as_ref().map(|(from, reach)| (*from, reach)),
                sites: &sites,
                filter,
                pictured: &pictured,
                contested: Contested {
                    timers: &timers,
                    names: Some(&defenders),
                    now,
                },
            };
            notes(mode, &inputs, system, all, now)
        };
        Scene {
            data,
            chart: map.chart.clone(),
            painted: map.painted.clone(),
            notes: Box::new(notes),
            notes_afar: mode == Mode::Mining,
            says_inside: mode.says_inside(),
            holder: Box::new(holder),
            logos: self.logos.clone(),
            intel: map.intel.clone(),
            news: map.news.clone(),
            eyes: map.eyes.clone(),
            now,
            linked: (self.card.iter().map(|c| (c.system, c.area, 1.0)))
                .chain(self.popups.iter().map(|p| (p.system, p.area, p.left)))
                .map(|(system, area, left)| Linked {
                    system,
                    area: map.along(system, area),
                    left,
                })
                .collect(),
            beside: (self.covered(map.lens.borrow().size, cx).into_iter())
                .chain(self.buttons_at.get())
                .chain(self.legend_shown())
                .chain([self.feed_area(cx)])
                .chain(self.timers_cover(cx))
                .chain(rows::taken(map, &numbers))
                .collect(),
            origin: map.lens.borrow().origin,
            ships_around: map.settings.ships_around,
            own: map.own.clone(),
            wormholes: (map.shared.intel.read(cx).wormholes_there())
                .map(|(system, hole)| (system, hole.time))
                .collect(),
            contested: map.flagged(),
            portraits: map.settings.portraits,
            faces: self.faces.clone(),
            icons: Box::new(icons),
            site_labels: map.settings.site_labels,
            sites: map.sites.clone(),
            ores: self.ores.clone(),
            bridges: map.bridges.clone(),
            rows: map.rows.clone(),
            numbers,
            seen: map.seen.clone(),
            ways: self.ways_lit(t, cx),
            positions: map.shared.intel.read(cx).positions.clone(),
            hovered: (self.menu_of.map(|(system, _)| system).or(self.hovered))
                .and_then(|s| map.chart.node(s)),
            picked: map.picked.and_then(|s| map.chart.node(s)),
            hovered_region: self.lit_region(window, cx),
            pressed: self
                .drag
                .as_ref()
                .filter(|d| d.is_click())
                .and_then(|d| d.on),
            tokens: *t,
            font: font(cx),
        }
    }

    /// The chart. What goes over it is settled first: names make room for
    /// popups.
    fn under(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(window, cx);
        self.lay_rows(cx);
        self.room_for_legend(cx);
        self.keep_in_view(window, cx);
        self.details = self.details(window, cx);
        self.look_up_faces(window, cx);
        self.look_up_ores(window, cx);
        self.look_up_holders(window, cx);
        self.card = self.put_card(cx);
        if self.card.is_none() {
            self.over_card = false;
        }
        (self.popups, self.left_out) = self.open_popups(cx);
        self.let_go_of_gone();
        self.draw_soon(cx);
        if self.details.is_none() {
            self.row = None;
        }
        let details = self.details.as_ref().map(|(_, details)| details.clone());
        let earlier = details.as_ref().and_then(|d| d.earlier.as_ref());
        let card: Vec<&Popup> = (details.as_ref().map(|d| &d.now))
            .into_iter()
            .chain(earlier.map(|e| &e.popup))
            .collect();
        self.look_up_pilots(&card, window, cx);
        let lens = self.state.read(cx).lens.clone();
        let measured = lens.clone();
        let view = cx.entity_id();
        let scene = Rc::new(self.scene(&t, window, cx));
        let over = self.overview(&scene, window, cx);
        self.room_for_legend(cx);
        // The chart comes back over where they flew to.
        let none = if self.state.read(cx).shows_regions() {
            0.0
        } else {
            1.0
        };
        let seen = over.as_ref().map_or(none, |(_, landed)| *landed);
        self.overview = over.map(|(over, _)| Rc::new(over));
        let regions = self.overview.clone().map(|over| {
            let (scene, lens, on_top) = (scene.clone(), lens.clone(), self.on_top.clone());
            let paint = move |bounds, _, window: &mut Window, cx: &mut gpui::App| {
                scene.paint_overview(&over, &lens, &on_top, bounds, window, cx)
            };
            gpui::canvas(|_, _, _| {}, paint).absolute().size_full()
        });
        let (shaped, on_top) = (self.shaped.clone(), self.on_top.clone());
        let chart = gpui::canvas(
            move |bounds, _, cx| {
                // The popups go by the map's size: again, now that it's
                // another one.
                let (w, h) = (bounds.size.width.into(), bounds.size.height.into());
                if measured.borrow().size != (w, h) {
                    measured.borrow_mut().size = (w, h);
                    cx.defer(move |cx| cx.notify(view));
                }
            },
            move |bounds, _, window, cx| {
                if seen > 0.0 {
                    scene.paint(&lens, &shaped, &on_top, bounds, window, cx);
                }
            },
        );
        div()
            .relative()
            .size_full()
            .children(regions)
            .child(chart.absolute().size_full().opacity(seen))
            .into_any_element()
    }

    /// Where the legend is, unless it's hidden: under the card picked, it
    /// would show only in bits beside it. Names keep off it.
    fn legend_shown(&self) -> Option<Area> {
        let legend = self.legend_at.get()?;
        let under_card = self.card.is_some_and(|c| overlaps(c.area, legend));
        (!under_card).then_some(legend)
    }

    /// The names that matter most, the legend, the popups and the card.
    fn over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(window, cx);
        let list = self.intel_list(&t, cx);
        let legend = self.legend(&t, cx);
        let legend =
            legend.filter(|_| self.legend_at.get().is_none() || self.legend_shown().is_some());
        // It's measured all the same: another one may have room.
        let no_legend = self.legend_at.no_room.get();
        let legend = legend.map(|d| d.when(no_legend, |d| d.opacity(0.0)));
        let buttons = self.buttons(&t, cx);
        let timers = self.timers(&t, window, cx);
        let popups = self.popups(&t, window, cx);
        let card = self.card(&t, window, cx);
        let list = list.zip(self.list_opens(cx)).map(|(list, opens)| {
            let (_, h) = self.state.read(cx).lens.borrow().size;
            div()
                .absolute()
                .left(px(opens.left))
                .map(|d| match opens.down {
                    true => d.top(px(opens.edge)),
                    false => d.bottom(px(h - opens.edge)),
                })
                .max_h(px(opens.most))
                .flex()
                .flex_col()
                .child(list)
        });
        let own_tip = self.own_tip(&t, cx);
        let left_out = self.left_out_of_rows(&t, cx);
        let regions = self.spoken_regions(&t, window, cx);
        let region_tip = self.region_tip(&t, window, cx);
        let map = self.state.read(cx);
        let lost = map.tab == Tab::Nearby && map.centre().is_none();
        let on_top = self.on_top.clone();
        let names = gpui::canvas(
            |_, _, _| {},
            move |_, _, window, cx| on_top.borrow().paint(&t, window, cx),
        );
        div()
            .relative()
            .size_full()
            .child(names.absolute().size_full())
            // Unless it's around a region.
            .when(
                frame::shows_ring(&self.focus, window) && !self.has_ring(window, cx),
                |d| d.child(frame::edge_ring(color(t.border_primary))),
            )
            .children(left_out)
            .children(regions)
            .children(region_tip)
            .children(own_tip)
            .children(legend)
            .child(buttons)
            .children(timers)
            .children(popups)
            .children(card)
            .children(list)
            .when(lost, |d| {
                let why = map
                    .lost(map.chosen(), cx)
                    .map(|why| format!("{why} "))
                    .unwrap_or_default();
                let said = format!("{why}Type a system above to see what's around it.");
                d.child(
                    div()
                        .absolute()
                        .top(size::S8)
                        .left(size::S8)
                        .child(Note::new(said, Tone::Secondary)),
                )
            })
            .into_any_element()
    }
}

impl Render for MapView {
    /// Every step of the ships comes by here: what takes time is in the
    /// parts.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        // What had the keyboard is gone, such as a row of old intel.
        if window.focused(cx).is_none() {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        if std::mem::take(&mut self.to_choice) {
            if let Some(list) = self.list.as_ref().map(|(list, _)| list.clone()) {
                window.defer(cx, move |window, cx| {
                    list.update(cx, |list, cx| list.focus_choice(window, cx));
                });
            }
        }
        let stays = self.state.read(cx).stays_put();
        let cursor = match (
            &self.drag,
            self.hovered.is_some() || self.over_region.is_some(),
        ) {
            // Regions stay where they are, and rows while they fit.
            (Some(drag), _) if !drag.is_click() && !stays => CursorStyle::ClosedHand,
            (_, true) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        };
        let all = || StyleRefinement::default().absolute().size_full();
        let said = waypoints::said(&self.state.read(cx).shared.waypoints, &t, cx);
        let chart = div()
            .id("chart")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .cursor(cursor)
            .role(Role::Group)
            .aria_label("Map")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right))
            .on_mouse_move(cx.listener(Self::pointer))
            .on_hover(cx.listener(Self::enter))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    if view.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(Self::wheel))
            .child(self.under.clone().cached(all()))
            .child(self.ships.clone())
            // Tab reaches the button after the toolbar, before what's in
            // the list or on a card, though it's drawn over them.
            .child(tab_group(1).child(self.over.clone().cached(all())))
            .child(tab_group(0).child(self.feed.clone()))
            .children(said.map(|said| {
                // Over the buttons at the bottom, which stay in reach.
                (div().absolute().left_0().right_0())
                    .bottom(size::CONTROL + size::S8 * 2.)
                    .flex()
                    .justify_center()
                    .px(size::S12)
                    .child(said)
            }));
        let bar = column(size::S8)
            .flex_none()
            .px(size::S12)
            .pt(size::S4)
            .pb(size::S8)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S12)
                    .child(div().flex_1().min_w_0().child(self.tabs(cx)))
                    .child(self.search_box(&t, window, cx)),
            )
            .child(self.options(&t, cx))
            .when(self.state.read(cx).settings.options_open, |d| {
                d.child(self.intel_options(&t, cx))
                    .child(self.show_options(&t, cx))
                    .child(self.place_options(&t, cx))
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::window_key))
            .child(bar)
            .child(chart)
            .child(self.menu.clone())
    }
}

/// What Tab reaches in this order among the map's other groups, though no
/// tab stop of its own; all of the map.
fn tab_group(at: isize) -> Div {
    (div().absolute().inset_0())
        .tab_index(at)
        .tab_group()
        .tab_stop(false)
}

/// Who may use the Ansiblexes on the map: since that day EVE lets nobody else.
const ANSIBLEXES: &str = "Since 22 September 2026, only pilots of the alliance that holds \
    sovereignty over the system an Ansiblex is in can jump from there, and its owner can leave \
    some of them out. No capitals can, except Rorquals, freighters and jump freighters.\n\
    EVE doesn't say who may use which, or which ones are online.";

/// When a wormhole was last told of, and by whom.
fn wormhole_says(hole: &Wormhole, now: i64) -> String {
    let when = format!("{} ago", crate::clock::ago(now - hole.time));
    let mut lines = vec![format!("{}, {when}", hole.name())];
    lines.extend(hole.mentions.iter().map(|m| match &m.by {
        by @ Source::Kind(_) => format!("From {}", by.name()),
        by => format!("In {}", by.name()),
    }));
    lines.join("\n")
}

/// What the option for Ansiblexes says: what it takes to find them, or how
/// long ago they were `read`, in seconds.
fn bridges_say(known: &Known, read: Option<i64>) -> String {
    let logins = known.logins();
    if *known != Known::Unread && structures::able(logins).is_empty() {
        // A login from before may not allow it.
        let again = if logins.is_empty() { "" } else { " again" };
        return format!(
            "The Ansiblexes that your characters can see, as lines. For that, log a \
             character in with EVE{again}."
        );
    }
    let read = read.map(|secs| format!("\nRead {} ago.", ago(secs)));
    format!(
        "The Ansiblexes that your characters can see, as lines.{}",
        read.unwrap_or_default()
    )
}

/// Whose logins don't let a system's structures be looked for, if any.
fn lacks_search(known: &Known) -> Option<String> {
    let Known::Read(logins) = known else {
        return None;
    };
    let lack = logins.iter().filter(|l| !l.allows(Use::Search));
    let lack: Vec<&str> = lack.map(|l| l.name.as_str()).collect();
    let words = Use::Search.words();
    (!lack.is_empty()).then(|| format!("Log in again for {words}: {}.", lack.join(", ")))
}

/// The lines of the list of places: a group, or one of its types.
fn kind_lines() -> Vec<(&'static str, &'static [&'static str], bool)> {
    let mut lines = Vec::new();
    for group in kinds::GROUPS.iter().filter(|g| !g.kinds.is_empty()) {
        lines.push((group.title, group.kinds, false));
        if group.kinds.len() > 1 {
            let each = group.kinds.chunks(1).map(|kind| (kind[0], kind, true));
            lines.extend(each);
        }
    }
    lines
}

#[cfg(test)]
mod search_tests {
    use super::*;

    #[test]
    fn says_whose_login_lacks_the_search() {
        let known = |uses: &[Use]| Known::Read(vec![Login::made_up(1, "Ana Prime", uses)]);
        assert_eq!(lacks_search(&known(&Use::ALL)), None);
        assert_eq!(
            lacks_search(&known(&[Use::Assets])).as_deref(),
            Some("Log in again for structures of a system: Ana Prime.")
        );
        assert_eq!(lacks_search(&Known::Read(Vec::new())), None);
        assert_eq!(lacks_search(&Known::Unread), None);
    }

    #[test]
    fn says_what_ansiblexes_need() {
        let known = |uses: &[Use]| Known::Read(vec![Login::made_up(1, "Ana Prime", uses)]);
        let says = |known: &Known| bridges_say(known, Some(120));
        assert!(says(&Known::Read(Vec::new())).ends_with("log a character in with EVE."));
        assert!(says(&known(&[Use::Search])).ends_with("log a character in with EVE again."));
        assert!(says(&known(&Use::ALL)).contains("\nRead "));
        assert!(!bridges_say(&Known::Unread, None).contains("log a character in"));
    }
}

/// Whose logins don't let the icons and the Ansiblexes that are on be drawn,
/// if any.
fn lacks(settings: &MapSettings, known: &Known) -> Option<String> {
    let uses = [
        (settings.assets, Use::Assets),
        (settings.home_stations || settings.jump_clones, Use::Clones),
    ];
    let uses: Vec<Use> = (uses.iter())
        .filter_map(|(on, what)| on.then_some(*what))
        .collect();
    let Known::Read(logins) = known else {
        return None;
    };
    let words = uses.iter().map(|u| u.words()).collect::<Vec<_>>();
    if logins.is_empty() {
        if uses.is_empty() {
            return None;
        }
        let words = words.join(", ");
        return Some(format!(
            "Only a character that's logged in can tell of its {words}."
        ));
    }
    let mut lines = Vec::new();
    let mut say = |words: &str, allows: &dyn Fn(&Login) -> bool| {
        let lack = logins.iter().filter(|l| !allows(l));
        let lack: Vec<&str> = lack.map(|l| l.name.as_str()).collect();
        if !lack.is_empty() {
            lines.push(format!("Log in again for {words}: {}.", lack.join(", ")));
        }
    };
    for what in uses {
        say(what.words(), &|login| login.allows(what));
    }
    if settings.ansiblex_routes {
        let able = structures::able(logins);
        // With none, the option is disabled, and its tooltip says why.
        if !able.is_empty() {
            say("Ansiblexes", &|login| able.contains(&login.id));
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn a_plate_opens_no_popup_in_its_own_place() {
        let on = |shown| Some((7, shown, ((0.0, 0.0), (9.0, 9.0))));
        assert_eq!(asks_for_popup(Some(7), on(Shown::Plate)), None);
        assert_eq!(asks_for_popup(Some(7), on(Shown::Faces)), Some(7));
        assert_eq!(asks_for_popup(Some(7), None), Some(7));
    }

    #[test]
    fn says_whose_login_lacks_what() {
        let settings = MapSettings::default();
        let known = |uses: &[Use]| Known::Read(vec![Login::made_up(1, "Ana Prime", uses)]);
        assert_eq!(lacks(&settings, &known(&Use::ALL)), None);
        let old = lacks(
            &settings,
            &known(&[Use::Assets, Use::Search, Use::Structures]),
        );
        let want = "Log in again for home station and jump clones: Ana Prime.";
        assert_eq!(old.as_deref(), Some(want));
        assert!(lacks(&settings, &Known::Read(Vec::new())).is_some());
        assert_eq!(lacks(&settings, &Known::Unread), None);
        let off = MapSettings {
            assets: false,
            home_stations: false,
            jump_clones: false,
            ..settings
        };
        // The option for Ansiblexes is disabled then, and says why itself.
        assert_eq!(lacks(&off, &Known::Read(Vec::new())), None);
    }

    #[test]
    fn says_whose_login_finds_no_ansiblexes() {
        let mut settings = MapSettings {
            assets: false,
            home_stations: false,
            jump_clones: false,
            ..MapSettings::default()
        };
        let known = Known::Read(vec![
            Login::made_up(1, "Ana Prime", &[Use::Search, Use::Structures]),
            // It takes both.
            Login::made_up(2, "Mira Testpilot", &[Use::Structures]),
            Login::made_up(3, "Ben Sample", &[Use::Search]),
        ]);
        let want = "Log in again for Ansiblexes: Mira Testpilot, Ben Sample.";
        assert_eq!(lacks(&settings, &known).as_deref(), Some(want));
        let none = Known::Read(vec![Login::made_up(1, "Ana Prime", &[Use::Search])]);
        assert_eq!(lacks(&settings, &none), None);
        settings.ansiblex_routes = false;
        assert_eq!(lacks(&settings, &known), None);
    }
}
