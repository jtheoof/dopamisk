//! The map's window: the tabs and the search, what systems are coloured
//! by, the chart, and over it the popups, the legend and the system
//! picked.
//!
//! Drag or the arrows move the map, the wheel or + and - zoom, Space or 0
//! shows all of it, Enter where the main is, F follows them, Escape closes
//! the popups, then lets go of the system picked, Ctrl+F searches.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    deferred, div, prelude::*, px, relative, svg, AnyElement, Context, CursorStyle, Div, Entity,
    FocusHandle, Focusable as _, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollEvent, ScrollHandle, SharedString, StyleRefinement, Task,
    WeakEntity, Window,
};

use gpui_component::scroll::ScrollableElement as _;

use super::canvas::{self, Hit, OnTop, Scene, Shaped, REACH};
use super::history;
use super::popup;
use super::ships::Ships;
use super::symbols;
use super::{Map, Shared, Tab, MOST_JUMPS};
use crate::clock::ago;
use crate::config::{FeedIntel, MapSettings};
use crate::feed::Entry;
use crate::intel::popup::{Most, Popup};
use crate::intel::positions::now;
use crate::map::chart::{Camera, Chart, Kind};
use crate::map::colors::{age_color, notes, rounded_security, security_color, Inputs, Mode};
use crate::map::intel::Age;
use crate::map::jump_range::Ship;
use crate::map::mining;
use crate::map::popup::{contains, left, on_the_way, place, steps_in, Area, Room, Spot, XY};
use crate::map::search::{self, Found};
use crate::map::ships;
use crate::mining::book::{Now, Site, Source};
use crate::mining::settings::Filter;
use crate::mining::time::span;
use crate::panel::app::show_screen;
use crate::panel::kit::frame;
use crate::panel::kit::{
    column, icons, row, set_text, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown, HelpIcon,
    InputEvent, InputState, Link, Note, Tabs, TextInput, Tip as _, Tone, Truncated,
};
use crate::panel::pilots::Viewer;
use crate::panel::screens::intel_card;
use crate::panel::screens::intel_rows::{
    elsewhere, no_intel, nothing_near, options_button, Pointer,
};
use crate::panel::theme::{color, font, size, text, tokens};
use crate::panel::tokens::{Rgb, Tokens};
use crate::panel_bridge::{self, UiRequest};

/// A press that moves less than this is a click, in pixels.
const CLICK: f32 = 4.0;
/// How far an arrow key moves the map, in pixels, and a key zooms it.
const STEP: f32 = 80.0;
const ZOOM: f32 = 1.25;
/// How far the wheel turns, in pixels, for the map to be e times bigger.
const WHEEL: f32 = 250.0;
const KEYS: &str = "Drag or the arrow keys move the map, the wheel or + and - zoom, \
    Space or 0 shows all of it. Enter shows where your main is, F follows them, Ctrl+F searches, Esc closes the popups, then a \
    system's details, then the history. \
    Click a system for its details, or a region's name to open it.";
/// The most the search lists.
const RESULTS: usize = 10;
/// The pilots of the first entries of the list looked up, for the worst
/// tag: as many as there's an allowance for at once.
const TAGGED: usize = 30;
/// How far from the details a system picked is moved, if it was under
/// them: its name has room.
const CLEAR_OF: f32 = 120.0;
/// The most popups that open by themselves, the nearest to my characters
/// first, and the most rows in one; and in the details of a system.
const POPUPS: usize = 2;
/// The most sites to mine in the details: a website could list any number.
const SITES: usize = 40;
const IN_POPUP: Most = Most {
    pilots: 5,
    ships: 3,
    lost: 1,
};
const IN_CARD: Most = Most {
    pilots: 20,
    ships: 10,
    lost: 5,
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

/// The details of the system picked.
#[derive(Clone, Copy, PartialEq)]
struct Card {
    system: usize,
    at_left: bool,
    /// The list was there when it was settled.
    listing: bool,
}

/// A colour of the legend.
fn swatch(ink: gpui::Hsla) -> Div {
    div().flex_none().size(size::SWATCH).rounded_full().bg(ink)
}

/// Intel in the legend and the details: a glow in a ring, wide while it's
/// fresh, as on the map. A disc is what systems are coloured by.
fn glow(ink: gpui::Hsla, fresh: bool) -> Div {
    let glow = swatch(ink.opacity(0.35)).border_color(ink);
    match fresh {
        true => glow.border_2(),
        false => glow.border_1(),
    }
}

/// For what starts with a small letter after a site's name on the map, and
/// is alone here.
fn capital(said: &str) -> String {
    let mut chars = said.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

/// How far from the middle the middle of what's left is, beside something
/// so wide.
fn to_the_left(wide: f32, at_left: bool) -> f32 {
    match at_left {
        true => -wide / 2.0,
        false => wide / 2.0,
    }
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

/// A field that takes a system; empty for the main's.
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
    from: SystemField,
    around: SystemField,
    /// A system.
    hovered: Option<usize>,
    /// The region whose name the pointer is over.
    over_region: Option<u32>,
    /// The popups of the last frame, and the systems whose popup would
    /// have opened as well with fewer of them, or more room.
    popups: Vec<Open>,
    left_out: Vec<usize>,
    /// While one fades, or the list waits.
    soon: Option<Task<()>>,
    /// Whose popup the pointer is on, as it was then: its rows stay in
    /// their places, whatever comes in meanwhile.
    held: Option<(usize, Rc<Popup>)>,
    /// Where the pointer was last, from the map's corner.
    pointer: Option<XY>,
    /// Where the system pointed at was drawn, from the map's corner.
    system_at: XY,
    options_open: bool,
    /// The intel in the details of the last frame, and whether its rows
    /// stay in their places: the pointer or the keyboard is on them.
    details: Option<(usize, Rc<Popup>)>,
    over_rows: bool,
    /// The row the keyboard is on.
    row: Option<usize>,
    rows: ScrollHandle,
    card: Option<Card>,
    /// Which intel is listed.
    which: Choices<Choice<FeedIntel>>,
    /// The keyboard goes there with the next frame.
    to_choice: bool,
    /// The list as it's shown, whether its rows wait for the pointer, the
    /// row the keyboard is on, and how far it's scrolled.
    listed: Rc<Vec<Rc<Entry>>>,
    resting: Pointer,
    listed_row: Option<usize>,
    listed_rows: ScrollHandle,
    /// The sites to mine in the details, and the system they're of.
    sites_scroll: ScrollHandle,
    sites_focus: FocusHandle,
    sites_of: Option<usize>,
    /// The entry pressed last.
    pressed: Option<u64>,
    /// Where the list was drawn, from the map's corner.
    list_at: Rc<Cell<Option<Area>>>,
    /// What the keyboard is on inside the list, and inside the details.
    list_focus: FocusHandle,
    card_focus: FocusHandle,
    /// Where the legend was drawn, from the map's corner.
    legend_at: Rc<Cell<Option<Area>>>,
    /// And the buttons at the bottom right.
    buttons_at: Rc<Cell<Option<Area>>>,
    drag: Option<Drag>,
    _subs: Vec<gpui::Subscription>,
}

impl MapView {
    pub fn new(
        state: Entity<Map>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (mode, pick_mode) = Choices::new(window, cx, |view: &mut Self, mode, _, cx| {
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
        let (which, pick_which) = Choices::new(window, cx, |view: &mut Self, which, _, cx| {
            view.choose_intel(which, cx)
        });
        let (from, type_from) = SystemField::new(window, cx, |v| &mut v.from, Map::set_from);
        let (around, type_around) =
            SystemField::new(window, cx, |v| &mut v.around, Map::set_around);
        let search = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe_in(&search, window, |view, _, ev, window, cx| match ev {
            // Emptied by its ×, it doesn't say so: what was found before
            // is only good for what's there now.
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
        let mut view = MapView {
            under: part(Self::under, cx),
            ships: cx.new(|_| Ships::new(ships)),
            over: part(Self::over, cx),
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
            from,
            around,
            hovered: None,
            over_region: None,
            popups: Vec::new(),
            left_out: Vec::new(),
            soon: None,
            held: None,
            pointer: None,
            system_at: (0.0, 0.0),
            options_open: false,
            details: None,
            over_rows: false,
            row: None,
            rows: ScrollHandle::new(),
            card: None,
            which,
            to_choice: false,
            listed: Rc::default(),
            resting: Pointer::default(),
            listed_row: None,
            listed_rows: ScrollHandle::new(),
            sites_scroll: ScrollHandle::new(),
            sites_focus: cx.focus_handle().tab_stop(true),
            sites_of: None,
            pressed: None,
            list_at: Rc::default(),
            list_focus: cx.focus_handle(),
            card_focus: cx.focus_handle(),
            legend_at: Rc::default(),
            buttons_at: Rc::default(),
            drag: None,
            _subs: vec![
                pick_mode,
                pick_ship,
                pick_filter,
                pick_level,
                pick_jumps,
                pick_which,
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
                cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            ],
        };
        view.sync(window, cx);
        view
    }

    /// State → widgets.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let (data, mode, ship) = (map.data, map.mode, map.ship);
        let (level, jumps) = (map.settings.jump_calibration, map.settings.nearby_jumps);
        let (from, around) = (map.from, map.around);
        let (listed, which) = (map.shared.config(cx).feed.intel, map.intel_choices(cx));
        let filter = map.settings.sites;
        let name = |system: Option<usize>| system.map_or("", |s| data.systems[s].name.as_str());
        let modes = choices(Mode::ALL, |m| m.name().into());
        self.mode.set(modes, Some(&mode), window, cx);
        let ships = choices(Ship::ALL, |s| s.name().into());
        self.ship.set(ships, Some(&ship), window, cx);
        let filters = Filter::ALL.map(|(filter, label)| Choice::new(filter, label));
        self.filter.set(filters.into(), Some(&filter), window, cx);
        let levels = choices((0..=5).rev(), |l| format!("Level {l}").into());
        self.level.set(levels, Some(&level), window, cx);
        let counts = choices(1..=MOST_JUMPS, |n| match n {
            1 => "1 jump".into(),
            n => format!("{n} jumps").into(),
        });
        self.jumps.set(counts, Some(&jumps), window, cx);
        let which = which.map(|(which, label)| Choice::new(which, label));
        self.which.set(which.into(), Some(&listed), window, cx);
        self.from.show(from, name(from), window, cx);
        self.around.show(around, name(around), window, cx);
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
            Found::System(system) => map.show(system, cx),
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
        let mut lens = map.lens.borrow_mut();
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

    /// Close the popups that opened by themselves; without any, the
    /// details; without those, the list.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let by_itself = |system: &usize| map.opens_popup(*system, now(), cx);
        let (picked, listing) = (map.picked.is_some(), map.listing);
        if self.popups.iter().any(|p| by_itself(&p.system)) {
            // Those out of sight too, or under the list.
            let new = map.intel.keys().copied().filter(by_itself).collect();
            self.close_popups(new, cx);
        } else if picked {
            self.unpick(window, cx);
        } else if listing {
            self.list(false, window, cx);
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let modifiers = &ev.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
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
            "enter" if self.focus.is_focused(window) => self.focus_main(cx),
            "space" if self.focus.is_focused(window) => self.fit(cx),
            "f" => {
                let follow = !self.state.read(cx).follow;
                self.state.update(cx, |map, cx| map.set_follow(follow, cx));
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Show all of the chart, beside the details and the list.
    fn fit(&mut self, cx: &mut Context<Self>) {
        let beside = self.beside(cx);
        let fit = |_, chart: &Chart, (w, h): (f32, f32)| {
            let (wide, at_left) = beside?;
            let fit = Camera::fit(chart, w - wide, h);
            Some(fit.aside((to_the_left(wide, at_left), 0.0)))
        };
        self.look(fit, cx);
    }

    /// Show where the main is, in the middle of what nothing covers.
    fn focus_main(&mut self, cx: &mut Context<Self>) {
        let beside = self.beside(cx);
        let left = beside.map_or(0.0, |(wide, at_left)| to_the_left(wide, at_left));
        let (w, h) = self.state.read(cx).lens.borrow().size;
        // Above the legend if it's there.
        let legend = self.legend_at.get().filter(|((_, top), (right, _))| {
            let room = f32::from(size::S24);
            w / 2.0 - left < right + room && h / 2.0 > top - room
        });
        let up = legend.map_or(0.0, |((_, top), _)| (h - top) / 2.0);
        (self.state).update(cx, |map, cx| map.focus_main((left, up), cx));
    }

    /// Close the details. The keyboard goes back to the map if it was on
    /// them.
    fn unpick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.card_focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        self.state.update(cx, |map, cx| map.pick(None, cx));
    }

    /// List what was reported lately, or put the list away.
    fn list(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on && self.list_focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        (self.resting, self.listed_row) = Default::default();
        // What's new is at the top.
        self.listed_rows.set_offset(Point::default());
        self.state.update(cx, |map, cx| map.list(on, cx));
    }

    /// Choose which intel is listed and opens popups.
    fn choose_intel(&mut self, which: FeedIntel, cx: &mut Context<Self>) {
        // Listed at once, whatever is pointed at.
        (self.resting, self.listed, self.listed_row) = Default::default();
        self.listed_rows.set_offset(Point::default());
        self.state.update(cx, |map, cx| map.set_intel(which, cx));
    }

    /// An entry of the list was pressed: show its system. The list gets
    /// shorter for the details, but keeps the entry in sight.
    fn press_entry(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.listed.get(i) else {
            return;
        };
        let Some(system) = entry.system else { return };
        self.pressed = Some(entry.id);
        self.listed_rows.scroll_to_item(i);
        self.state.update(cx, |map, cx| map.look_at(system, cx));
        cx.notify();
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
        self.pointer = Some(self.on_map(ev.position, cx));
        if self.is_on_its_way() {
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
        if (hovered, over_region) != (self.hovered, self.over_region) {
            (self.hovered, self.over_region) = (hovered, over_region);
            cx.notify();
        }
    }

    fn release(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if !self.drag.take().is_some_and(|d| d.is_click()) {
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
            .closable_from(2)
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
        let wide = |width: Pixels| div().flex_none().w(width);
        let label = |said: &'static str| {
            div()
                .flex_none()
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child(said)
        };
        let home = map.home.map(|h| map.data.systems[h].name.as_str());
        let field = |field: &SystemField, name: &'static str| {
            let placeholder = match home {
                Some(home) => format!("{home} (my main)"),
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
        let state = self.state.clone();
        row()
            .child(label("Colors").w(size::OPTIONS_LABEL))
            .child(
                wide(size::MAP_COLORS)
                    .child(Dropdown::new(&self.mode).accessibility_label("Colors")),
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
            })
            .when(map.tab == Tab::Nearby, |d| {
                d.child(field(&self.around, "Around")).child(
                    wide(size::MAP_NUMBER)
                        .child(Dropdown::new(&self.jumps).accessibility_label("Jumps Around")),
                )
            })
            .child(
                Checkbox::new("follow")
                    .label("Follow My Main")
                    .checked(map.follow)
                    .on_change(move |on, _, cx| state.update(cx, |map, cx| map.set_follow(on, cx))),
            )
            .child(
                self.option("legend", "Legend", map.settings.legend, |s, on| {
                    s.legend = on
                }),
            )
            .child(HelpIcon::new("keys", KEYS))
            .child(
                options_button(self.options_open).on_click(cx.listener(|view, _, _, cx| {
                    view.options_open = !view.options_open;
                    cx.notify();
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
            .w(size::OPTIONS_LABEL)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child("Intel");
        let map = self.state.read(cx);
        let chosen = map.intel_chosen(cx);
        let view = cx.weak_entity();
        let follows = div()
            .flex()
            .items_center()
            .gap(size::S4)
            .text_size(text::DETAIL)
            .text_color(color(match settings.popups {
                true => t.text_secondary,
                false => t.text_disabled_label,
            }))
            .child(format!("{chosen}, as in"))
            .child(Link::to("to-history", "Intel History", move |cx| {
                let _ = view.update(cx, |view, cx| {
                    view.to_choice = true;
                    view.state.update(cx, |map, cx| map.list(true, cx));
                    cx.notify();
                });
            }));
        let none = map.no_alerts(cx).filter(|_| settings.popups);
        let none = none.map(|(why, can_help)| {
            let why = format!("{why}, so none opens by itself.");
            row()
                .child(Note::new(why, Tone::Negative).dense())
                .when(can_help, |d| {
                    d.child(Link::to("to-alerts", "Open Alerts", |cx| {
                        show_screen("Alerts", cx)
                    }))
                })
        });
        row()
            .child(label)
            .child(self.option(
                "popups",
                "Popups for New Intel",
                settings.popups,
                |s, on| s.popups = on,
            ))
            // Apart from the options that aren't about popups.
            .child(div().mr(size::S8).child(follows))
            .child(
                self.option("tags", "Tags and Danger", settings.tags, |s, on| {
                    s.tags = on
                }),
            )
            .child(self.option(
                "pictures",
                "Portraits and Logos",
                settings.pictures,
                |s, on| s.pictures = on,
            ))
            .child(self.option(
                "ships",
                "Ships Around Systems",
                settings.ships_around,
                |s, on| s.ships_around = on,
            ))
            // Where it moves none of the others.
            .children(none)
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
                .child(label)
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
        let mut intel = Vec::new();
        if wanted && !map.intel.is_empty() {
            let age = |age| color(Rgb(age_color(age)));
            intel.push((glow(age(Age::New), true), "Intel, last minute"));
            intel.push((glow(age(Age::Recent), true), "Intel, last 5 minutes"));
            intel.push((glow(age(Age::Old), false), "Older intel"));
            intel.push((glow(color(t.positive), false), "Reported clear"));
        }
        let drawn = wanted && map.settings.ships_around && {
            let lens = map.lens.borrow();
            canvas::has_ships(lens.camera(&map.chart).gap(&map.chart))
        };
        // Those of the whole chart: it stays as it is while the map moves.
        let there = map.intel.iter().filter(|_| drawn);
        let there = there.filter(|(system, _)| map.chart.node(**system).is_some());
        let (ships, left) = ships::named(there.map(|(_, intel)| &intel.ships[..]));
        let missing = match (map.mode, colors) {
            (_, true) => None,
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
            let link = Link::to("to-sources", "Set Up Mining Sources", |cx| {
                show_screen("Mining", cx)
            });
            div().flex().occlude().child(link)
        });
        if entries.is_empty() && hollow.is_none() && intel.is_empty() && missing.is_none() {
            self.legend_at.set(None);
            return None;
        }
        // Holders may share a colour: it's there once, with all of them.
        let mut last = None;
        let systems = column(size::S2)
            .children(entries.drain(..).map(|(ink, label)| {
                let again = last.replace(ink) == Some(ink);
                entry(swatch(ink).when(again, |d| d.invisible()), label)
            }))
            .children(hollow)
            .children(missing.map(|said| div().text_color(color(t.text_secondary)).child(said)))
            .children(to_sources)
            .when(colors && !intel.is_empty(), |d| d.child(div().h(size::S4)))
            .children(
                intel
                    .into_iter()
                    .map(|(glow, label)| entry(glow, label.into())),
            );
        let around = ships.iter().map(|&class| {
            let symbol = svg()
                .data(symbols::of(class).1)
                .flex_none()
                .size(size::SHIP)
                .text_color(color(symbols::ink(class, t)));
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .child(symbol)
                .child(symbols::label(class))
        });
        let left = (left > 0).then(|| {
            let ink = color(t.text_secondary);
            div().text_color(ink).child(format!("+{left} more"))
        });
        let (beside, at_right) = self.beside(cx).unwrap_or_default();
        let buttons = size::MAP_BUTTONS + size::S8;
        let room = map.lens.borrow().size.0 - beside - f32::from(size::S8 * 2. + buttons);
        let list = div()
            .absolute()
            .map(|d| match at_right {
                // The buttons are in the corner.
                true => d.right(size::S8 + buttons),
                false => d.left(size::S8),
            })
            .bottom(size::S8)
            // One column above the other where there's no room for both.
            .max_w(px(room.max(0.0)))
            .flex()
            .flex_wrap()
            .items_end()
            .gap(size::S16)
            .p(size::S8)
            .bg(color(t.map_background).opacity(0.8))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(systems)
            .when(!ships.is_empty(), |d| {
                d.child(column(size::S2).children(around).children(left))
            })
            .child(self.measured(&self.legend_at, cx));
        Some(list)
    }

    /// Where the main is, and all of the chart: at the bottom right, left
    /// of the details or the list.
    fn buttons(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let lost = self.state.read(cx).lost(cx);
        let label = "Focus Current Location";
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
            .on_click(press(Self::focus_main));
        let fit = Button::icon_only("fit", icons::fit(), "Fit to Window")
            .bare()
            .tip("Fit to Window (Space or 0)")
            .on_click(press(Self::fit));
        let right = match self.beside(cx) {
            Some((wide, false)) => px(wide),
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

    /// All the intel of the system picked.
    fn details(&self, cx: &gpui::App) -> Option<(usize, Rc<Popup>)> {
        let map = self.state.read(cx);
        let picked = map.picked?;
        let found = map.known.get(&picked).filter(|f| !f.is_empty())?;
        let held = self.over_rows || self.row.is_some();
        let before = self.details.as_ref().filter(|(s, _)| held && *s == picked);
        Some(before.cloned().unwrap_or_else(|| {
            let known = map.shared.pilots.read(cx);
            let stats = |id| known.stats(id);
            let types = crate::eve_data::types();
            (picked, Rc::new(Popup::new(found, IN_CARD, types, stats)))
        }))
    }

    /// Which side the details are on: the right, unless the system picked
    /// is there; always the right below the list. It's settled when it's
    /// picked. If they'd be over it all the same, the map moves.
    fn card_side(&self, cx: &gpui::App) -> Option<Card> {
        let map = self.state.read(cx);
        let (picked, listing) = (map.picked?, map.listing);
        let same = |c: &Card| c.system == picked && (c.listing || !listing);
        if let Some(card) = self.card.filter(same) {
            return Some(card);
        }
        let mut lens = map.lens.borrow_mut();
        lens.go(&map.chart);
        let (w, h) = lens.size;
        let wide = f32::from(size::MAP_CARD + size::S8 * 2.);
        let mut at_left = false;
        if let Some(node) = map.chart.node(picked).filter(|_| w > 0.0) {
            let at = map.chart.nodes[node].at;
            let mut camera = lens.camera(&map.chart);
            let (x, _) = camera.to_screen(at, w, h);
            let under = x > w - wide - REACH;
            at_left = under && !listing && x > wide + REACH;
            if under && !at_left && w > wide {
                let free = w - wide;
                let x = free - CLEAR_OF.min(free / 2.0);
                camera.centre.0 = at.0 + (w / 2.0 - x) / camera.scale;
                lens.cameras.insert(map.chart.kind, camera);
            }
        }
        Some(Card {
            system: picked,
            at_left,
            listing,
        })
    }

    /// What the details and the list take of the map's width, and whether
    /// it's at the left.
    fn beside(&self, cx: &gpui::App) -> Option<(f32, bool)> {
        let listing = self.state.read(cx).listing;
        let wide = match (self.card, listing) {
            (Some(_), _) => size::MAP_CARD,
            (None, true) => size::MAP_HISTORY,
            (None, false) => return None,
        };
        let at_left = self.card.is_some_and(|card| card.at_left);
        Some((f32::from(wide + size::S8 * 2.), at_left))
    }

    /// Where the details or the list are: nothing that says something
    /// goes under them. The details have their side of the map for
    /// themselves.
    fn covered(&self, (w, h): XY, cx: &gpui::App) -> Option<Area> {
        let (wide, at_left) = self.beside(cx)?;
        let left = if at_left { 0.0 } else { w - wide };
        let side = ((left, 0.0), (left + wide, h));
        let list = self.list_at.get().filter(|_| self.card.is_none());
        Some(list.unwrap_or(side))
    }

    /// The same, drawn.
    fn heard(
        &mut self,
        system: usize,
        details: &Popup,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, Div) {
        let (head, rows, row) = self.state.update(cx, |map, cx| {
            map.with_look(t, true, cx, |look, cx| {
                // As it is now, also while the rows are kept in their places.
                let (said, ink) = match map.intel.get(&system) {
                    Some(intel) if !intel.clear => {
                        let when = ago(look.now - intel.time);
                        let said = match intel.count {
                            0 => format!("Intel, {when} ago"),
                            1 => format!("1 hostile, {when} ago"),
                            n => format!("{n} hostiles, {when} ago"),
                        };
                        (said, Rgb(age_color(intel.age(look.now))))
                    }
                    other => {
                        let time = other.map_or(details.time, |i| i.time);
                        let when = ago(look.now - time);
                        (format!("Reported clear {when} ago"), t.positive)
                    }
                };
                let fresh = (map.intel.get(&system)).is_some_and(|i| i.is_fresh(look.now));
                let worst = intel_card::worst(&details.pilots, look).filter(|_| map.settings.tags);
                let head = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(size::S8)
                    .px(size::S12)
                    .text_size(text::BODY)
                    .child(glow(color(ink), fresh))
                    .child(said)
                    .children(worst)
                    .children(
                        intel_card::which_alerts(&map.alerts_of(system, cx))
                            .map(|which| HelpIcon::new("alerted", which).icon(icons::ALERTS)),
                    );
                let (rows, row) = intel_card::rows(details, system, look, window, cx);
                (head, rows, row)
            })
        });
        if let Some(row) = row.filter(|_| row != self.row) {
            self.rows.scroll_to_item(row);
        }
        self.row = row;
        // Only these scroll: what's around them is always there.
        let rows = div()
            .id("details-rows")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.rows)
            .on_hover(cx.listener(|view, over: &bool, _, cx| {
                view.over_rows = *over;
                cx.notify();
            }))
            .children(rows);
        let rows = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(rows)
            .vertical_scrollbar(&self.rows);
        (head, rows)
    }

    /// What's known of the system picked, and where to go from it.
    fn card(
        &mut self,
        details: Option<&Popup>,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let picked = self.state.read(cx).picked?;
        if self.sites_of.replace(picked) != Some(picked) {
            self.sites_scroll.set_offset(gpui::Point::default());
        }
        let heard = details.map(|details| self.heard(picked, details, t, window, cx));
        let (heard, rows) = heard.unzip();
        let map = self.state.read(cx);
        let s = &map.data.systems[picked];
        let region = map.data.region(s.region).map_or("", |r| r.name.as_str());
        let security = rounded_security(s.security);
        let fact = |label: &'static str, value: String| {
            div()
                .flex()
                .justify_between()
                .gap(size::S8)
                .child(
                    div()
                        .flex_none()
                        .text_color(color(t.text_secondary))
                        .child(label),
                )
                .child(div().min_w_0().child(Truncated::new(label, value)))
        };
        let mut facts = Vec::new();
        if let Some(away) = map.shared.intel.read(cx).jumps.get(&picked) {
            facts.push(fact("Jumps Away", away.to_string()));
        }
        if let Some(home) = map.home.filter(|&h| h != picked && map.is_on_map(h)) {
            let far = map.data.systems[home].light_years(s);
            facts.push(fact("Distance", format!("{far:.2} ly")));
        }
        if let Some(activity) = &map.status.activity {
            let a = activity.get(&picked).copied().unwrap_or_default();
            facts.push(fact("Jumps, Last Hour", a.jumps.to_string()));
            facts.push(fact("Ships Destroyed", a.ships.to_string()));
            facts.push(fact("Pods Destroyed", a.pods.to_string()));
            facts.push(fact("NPC Kills", a.npc_kills.to_string()));
        }
        if let Some(holder) = map.status.holders.as_ref().and_then(|h| h.get(&picked)) {
            if let Some(name) = map.status.names.get(holder) {
                facts.push(fact("Held By", name.clone()));
            }
        }
        let sites = map.sites.get(&picked).filter(|_| map.mode == Mode::Mining);
        let sited = sites.is_some();
        let sites = sites.map(|sites| self.sites(sites, t, window, cx));
        let go = |f: fn(&mut Map, usize, &mut Context<Map>)| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |map, cx| f(map, picked, cx))
            }
        };
        let mut buttons = ButtonRow::new();
        if map.tab != Tab::Region(s.region) {
            buttons = buttons.button(Button::new("region", "Region").on_click(go(
                |map, system, cx| {
                    let region = map.region_of(system);
                    map.open(Tab::Region(region), cx);
                    map.show(system, cx);
                },
            )));
        }
        if map.chart.kind
            != (Kind::Nearby {
                centre: picked,
                jumps: map.settings.nearby_jumps,
            })
        {
            buttons = buttons.button(Button::new("nearby", "Nearby").on_click(go(
                |map, system, cx| {
                    map.open(Tab::Nearby, cx);
                    map.set_around(Some(system), cx);
                },
            )));
        }
        buttons = buttons.button(Button::new("range", "Jump Range").on_click(go(
            |map, system, cx| {
                map.set_from(Some(system), cx);
                map.set_mode(Mode::JumpRange, cx);
            },
        )));
        // Alone in its process, the map has no alerts.
        let alone = map.shared.status.read(cx).one_window;
        let system_id = s.id;
        let notify = (!alone).then(|| {
            Button::new("notify", "Notify Me About This")
                .icon(icons::ALERTS)
                .tip("Start an alert for hostiles reported in this system")
                .on_click(move |_, _, _| {
                    panel_bridge::request(UiRequest::NewAlertFor(system_id));
                })
        });
        let card = column(size::S8)
            // As tall as there's room for.
            .min_h_0()
            .w(size::MAP_CARD)
            .py(size::S12)
            .track_focus(&self.card_focus)
            .occlude()
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_field))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(size::S8)
                    .px(size::S12)
                    .text_size(text::BODY)
                    .child(div().text_color(color(t.text_strong)).child(s.name.clone()))
                    .child(
                        div()
                            .text_color(color(Rgb(security_color(s.security))))
                            .child(format!("{security:.1}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(color(t.text_secondary))
                            .child(Truncated::new("card-region", region.to_string())),
                    )
                    .child(
                        Button::icon_only("unpick", icons::REMOVE, "Close Details")
                            .on_click(cx.listener(|view, _, window, cx| view.unpick(window, cx))),
                    ),
            )
            .children(heard)
            .children(rows)
            .children(sites)
            .child(
                column(size::S2)
                    .flex_none()
                    .px(size::S12)
                    .when(sited, |d| d.pt(size::S8))
                    .children(facts),
            )
            .child(
                column(size::S8)
                    .flex_none()
                    .px(size::S12)
                    .child(buttons)
                    .children(notify.map(|b| ButtonRow::new().button(b))),
            );
        Some(card)
    }

    /// All the sites of a system, with who told of each and when.
    fn sites(
        &self,
        sites: &[Site],
        t: &Tokens,
        window: &Window,
        cx: &gpui::App,
    ) -> impl IntoElement {
        let map = self.state.read(cx);
        let sources = &map.shared.config(cx).mining.sources;
        let now = now();
        let said = |site: &Site| {
            let who = match &site.source {
                Source::Scan => "Probe Scanner",
                Source::Hub => "Sovereignty hub",
                Source::Copied => "Copied table",
                Source::Set(id) => (sources.iter().find(|s| s.id == *id))
                    .map_or("A website", |source| source.name.as_str()),
            };
            let takes = site
                .respawn
                .map(|secs| format!(", returns after {}", span(secs)));
            let when = ago(now - site.heard);
            format!("{who}, {when} ago{}", takes.unwrap_or_default())
        };
        let more = sites.len().saturating_sub(SITES);
        let more = (more > 0).then(|| {
            let said = div().text_color(color(t.text_secondary));
            said.child(format!("+{more} more"))
        });
        let rows = sites.iter().take(SITES).enumerate().map(|(i, site)| {
            let ink = match site.now {
                Now::Mined(_) => t.text_secondary,
                _ => t.text,
            };
            let state = capital(&mining::state(site, now));
            column(size::S2)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(size::S8)
                        .child(
                            div()
                                .min_w_0()
                                .text_color(color(t.text_strong))
                                .child(Truncated::new(("site", i), site.name.clone())),
                        )
                        .child(div().flex_none().text_color(color(ink)).child(state)),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_color(color(t.text_secondary))
                        .child(Truncated::new(("site-source", i), said(site))),
                )
        });
        let list = div()
            .id("sites")
            .track_focus(&self.sites_focus)
            .on_key_down({
                let scroll = self.sites_scroll.clone();
                move |ev: &gpui::KeyDownEvent, window, cx| {
                    let page = scroll.bounds().size.height;
                    let mut at = scroll.offset();
                    match ev.keystroke.key.as_str() {
                        _ if ev.keystroke.modifiers.modified() => return,
                        "down" => at.y -= size::FORM_ROW,
                        "up" => at.y += size::FORM_ROW,
                        "pagedown" => at.y -= page,
                        "pageup" => at.y += page,
                        _ => return,
                    }
                    let end = scroll.max_offset().y;
                    at.y = at.y.clamp(-end, gpui::Pixels::ZERO);
                    scroll.set_offset(at);
                    cx.stop_propagation();
                    window.refresh();
                }
            })
            .flex()
            .flex_col()
            .min_h_0()
            .gap(size::S8)
            .px(size::S12)
            .overflow_y_scroll()
            .track_scroll(&self.sites_scroll)
            .children(rows)
            .children(more);
        let ring = frame::shows_ring(&self.sites_focus, window);
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(size::PREVIEW_MAX)
            .child(list)
            .vertical_scrollbar(&self.sites_scroll)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
    }

    /// Show the list as it is now, unless its rows wait for the pointer;
    /// once what's new at its top is shown, it's seen.
    fn settle_list(&mut self, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        if !map.listing {
            return;
        }
        let entries = map.shared.happened.read(cx).entries();
        if !Rc::ptr_eq(entries, &self.listed) {
            let now = Instant::now();
            if !self.listed.is_empty() && self.resting.holds(now) {
                self.resting.waiting.get_or_insert(now);
                return;
            }
            // What's pointed at stays there, and what's read when it's
            // scrolled down.
            let (top, offset) = (self.listed_rows.bounds().top(), self.listed_rows.offset());
            let pointed = self.resting.at.map(|y| y - top - offset.y);
            let read = (offset.y < Pixels::ZERO).then_some(-offset.y);
            if let Some(y) = pointed.or(read) {
                let by = history::moved(&self.listed, entries, y.into(), map.data);
                let offset = gpui::point(offset.x, offset.y - px(by));
                self.listed_rows.set_offset(offset);
            }
            self.listed = entries.clone();
        }
        self.resting.waiting = None;
        let at_top = f32::from(self.listed_rows.offset().y) > -1.0;
        if at_top {
            let ids: Vec<u64> = entries.iter().map(|e| e.id).collect();
            (map.shared.happened.clone()).update(cx, |happened, cx| happened.see(ids, cx));
        }
    }

    /// The button that lists what was reported lately, and how much is
    /// new in it.
    fn list_button(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let map = self.state.read(cx);
        let (listing, news) = (map.listing, map.shared.happened.read(cx).news());
        let label = if listing {
            "Hide Intel History"
        } else {
            "Show Intel History"
        };
        let news = news.asked + news.others;
        let said = match news {
            0 => label.to_string(),
            n => format!("{label}, {n} new"),
        };
        let button = Button::icon_only("history", icons::history(), label)
            .accessibility_label(said.clone())
            .tip(said)
            .selected(listing)
            .on_click(cx.listener(move |view, _, window, cx| view.list(!listing, window, cx)));
        let count = (news > 0).then(|| {
            div()
                .absolute()
                .top(-size::S4)
                .right(-size::S4)
                .px(size::S4)
                .h(size::CHECKBOX)
                .flex()
                .items_center()
                .bg(color(t.primary))
                .text_size(text::DETAIL)
                .text_color(color(t.map_background))
                .child(news.to_string())
        });
        div().relative().flex_none().child(button).children(count)
    }

    /// Why the list is empty, and what to do about it.
    fn nothing_listed(&self, cx: &mut Context<Self>) -> AnyElement {
        let map = self.state.read(cx);
        if let Some(why) = no_intel(&map.shared, cx) {
            return why;
        }
        let left_out = map.shared.happened.read(cx).left_out();
        let near = map.shared.happened.read(cx).range().near;
        let off = map.no_alerts(cx);
        let said = match (map.shared.config(cx).feed.intel, off) {
            (_, Some((why, _))) => format!("{why}, so nothing is listed."),
            (FeedIntel::Alerts, None) => "Nothing from your alerts yet.".into(),
            (FeedIntel::Near, _) if left_out > 0 => nothing_near(near, &map.shared, cx).into(),
            _ => "Nothing was reported yet. What's reported on the map is listed here.".into(),
        };
        let said = match (left_out, map.shared.config(cx).feed.intel) {
            (0, _) => said,
            (1, FeedIntel::Alerts) => format!("{said} There's other intel on 1 system."),
            (n, FeedIntel::Alerts) => format!("{said} There's other intel on {n} systems."),
            (n, _) => format!("{said} {}", elsewhere(n)),
        };
        let alerts = off.filter(|(_, can_help)| *can_help).map(|_| {
            Button::new("alerts", "Open Alerts").on_click(|_, _, cx| show_screen("Alerts", cx))
        });
        let all = (left_out > 0).then(|| {
            Button::new("all-intel", "Show All Intel")
                .on_click(cx.listener(|view, _, _, cx| view.choose_intel(FeedIntel::All, cx)))
        });
        let buttons: Vec<Button> = alerts.into_iter().chain(all).collect();
        column(size::S8)
            .px(size::S12)
            .pb(size::S8)
            .child(Note::new(said, Tone::Secondary))
            .when(!buttons.is_empty(), |d| {
                d.child(ButtonRow::new().buttons(buttons))
            })
            .into_any_element()
    }

    /// What was reported lately, the newest first.
    fn history(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.state.read(cx).listing {
            return None;
        }
        let entries = self.listed.clone();
        let view = cx.weak_entity();
        // One entry is picked, not all those of the system.
        let picked = self.state.read(cx).picked.and_then(|picked| {
            let pressed = |e: &Rc<Entry>| Some(e.id) == self.pressed;
            let here = |e: &Rc<Entry>| e.system == Some(picked);
            (entries.iter().position(|e| here(e) && pressed(e)))
                .or_else(|| entries.iter().position(here))
        });
        let (rows, row) = self.state.update(cx, |map, cx| {
            map.with_look(t, true, cx, |look, cx| {
                let jumps = map.shared.intel.read(cx).jumps.clone();
                let mut focused = None;
                let rows: Vec<_> = (entries.iter().enumerate())
                    .map(|(i, entry)| {
                        let view = view.clone();
                        let press = move |_: &mut Window, cx: &mut gpui::App| {
                            let _ = view.update(cx, |view, cx| view.press_entry(i, cx));
                        };
                        let jumps = entry.system.and_then(|s| jumps.get(&s));
                        let picked = picked == Some(i);
                        let (row, has_focus) =
                            history::row(entry, jumps.copied(), picked, look, press, window, cx);
                        focused = focused.or(has_focus.then_some(i));
                        row.when(i > 0, |d| d.border_t_1().border_color(color(t.divider)))
                    })
                    .collect();
                (rows, focused)
            })
        });
        if let Some(row) = row.filter(|_| row != self.listed_row) {
            self.listed_rows.scroll_to_item(row);
        }
        self.listed_row = row;
        let nothing = entries.is_empty().then(|| self.nothing_listed(cx));
        let map = self.state.read(cx);
        let chosen = match map.settings.popups {
            true => format!("Listed here, and opens popups: {}", map.intel_chosen(cx)),
            false => format!("Listed here: {}", map.intel_chosen(cx)),
        };
        let rows = div()
            .id("history-rows")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.listed_rows)
            .on_mouse_move(cx.listener(|view, ev: &MouseMoveEvent, _, _| {
                // Nothing to draw again for.
                view.resting.moved = Some(Instant::now());
                view.resting.at = Some(ev.position.y);
            }))
            // At its top, what's new is seen.
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .on_hover(cx.listener(|view, over: &bool, _, cx| {
                if !over {
                    (view.resting.moved, view.resting.at) = (None, None);
                    cx.notify();
                }
            }))
            // It scrolls too: there's little room above the details.
            .children(nothing)
            .children(rows);
        let title = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .pl(size::S12)
            .pr(size::S12)
            .text_size(text::BODY)
            .text_color(color(t.text_strong))
            .child("Intel History")
            .child(
                Button::icon_only("unlist", icons::REMOVE, "Close Intel History")
                    .on_click(cx.listener(|view, _, window, cx| view.list(false, window, cx))),
            );
        let list = column(size::S8)
            .min_h_0()
            .w(size::MAP_HISTORY)
            .pt(size::S12)
            .pb(size::S4)
            .track_focus(&self.list_focus)
            .occlude()
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_field))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(title)
            .child(
                div().flex_none().px(size::S12).child(
                    div()
                        .id("which")
                        // The longest are cut off.
                        .tip(chosen)
                        .child(Dropdown::new(&self.which).accessibility_label("Intel Listed")),
                ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .child(rows)
                    .vertical_scrollbar(&self.listed_rows),
            )
            .child(self.measured(&self.list_at, cx));
        Some(list)
    }

    /// The popups to show now: of the system pointed at, and of those
    /// with new intel, as long as there's room.
    fn open_popups(&mut self, cx: &gpui::App) -> (Vec<Open>, Vec<usize>) {
        let map = self.state.read(cx);
        let mut lens = map.lens.borrow_mut();
        lens.go(&map.chart);
        let (w, h) = lens.size;
        if w <= 0.0 {
            return Default::default();
        }
        let camera = lens.camera(&map.chart);
        let gap = camera.gap(&map.chart);
        let at = |system: usize| {
            let node = map.chart.node(system)?;
            Some(camera.to_screen(map.chart.nodes[node].at, w, h))
        };
        // The list, and the details of the system picked: no popup for
        // that one.
        let card = self.covered((w, h), cx);
        let fits = |system: &usize| Some(*system) != map.picked && map.intel.contains_key(system);
        let pointed = self.hovered.filter(fits);
        let jumps = &map.shared.intel.read(cx).jumps;
        let now = now();
        let mut new: Vec<(u32, i64, usize)> = Vec::new();
        let mut could: Vec<usize> = Vec::new();
        if canvas::is_close(gap) {
            let near = |system| jumps.get(system).copied().unwrap_or(u32::MAX);
            let theirs = (map.intel.iter())
                .filter(|(system, _)| map.opens_popup(**system, now, cx) && fits(system));
            let in_sight = |system| {
                let seen = |p| contains(((0.0, 0.0), (w, h)), p);
                at(system).is_some_and(|p| seen(p) && !card.is_some_and(|c| contains(c, p)))
            };
            new = (theirs.map(|(s, intel)| (near(s), -intel.time, *s)))
                .filter(|&(_, _, system)| in_sight(system))
                .collect();
            new.sort_unstable();
            could = new.iter().map(|n| n.2).collect();
            new.truncate(POPUPS);
            // That one is open already.
            new.retain(|n| Some(n.2) != pointed);
        }
        let before: HashMap<usize, Spot> = self.popups.iter().map(|p| (p.system, p.spot)).collect();
        // Those there stay where they are, and the others go around them.
        let mut systems: Vec<usize> = pointed.into_iter().chain(new.iter().map(|n| n.2)).collect();
        systems.sort_by_key(|system| !before.contains_key(system));
        let mine = map.shared.intel.read(cx);
        let matter = map
            .intel
            .keys()
            .chain(mine.positions.iter().map(|(_, s)| s));
        let matter: Vec<XY> = matter.filter_map(|&s| at(s)).collect();
        // What a popup nobody asked for never hides: what's going on
        // elsewhere, and my characters.
        let fresh = map.intel.iter().filter(|(_, i)| i.is_fresh(now));
        let keep: Vec<(usize, Area)> = (fresh.map(|(s, _)| s))
            .chain(mine.positions.iter().map(|(_, s)| s))
            .filter_map(|&s| {
                let (x, y) = at(s)?;
                Some((s, ((x - REACH, y - REACH), (x + REACH, y + REACH))))
            })
            .collect();
        let pilots = map.shared.pilots.read(cx);
        let mut open: Vec<Open> = Vec::new();
        let mut add = |system: usize, room: &Room, open: &mut Vec<Open>| -> bool {
            let Some(at) = at(system) else { return false };
            let held = self.held.as_ref().filter(|(s, _)| *s == system);
            let popup = held.map(|(_, popup)| popup.clone()).unwrap_or_else(|| {
                let found = map.known.get(&system).map_or(&[][..], Vec::as_slice);
                let types = crate::eve_data::types();
                Rc::new(Popup::new(found, IN_POPUP, types, |id| pilots.stats(id)))
            });
            let ships = map.settings.ships_around
                && (map.intel.get(&system)).is_some_and(|i| !i.ships.is_empty());
            let aside = canvas::clearance(gap, ships);
            let size = (popup::width(&popup).into(), popup::height(&popup).into());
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
                    Some(since) if !pointed => left(now - since),
                    _ => 1.0,
                },
            });
            true
        };
        for system in systems {
            let mut taken: Vec<Area> = open.iter().map(|p| p.area).chain(card).collect();
            let is_pointed = Some(system) == pointed;
            if !is_pointed {
                let others = keep.iter().filter(|(s, _)| *s != system);
                taken.extend(others.map(|&(_, area)| area));
                taken.extend(self.legend_at.get());
            }
            taken.extend(self.buttons_at.get());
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
            };
            let done = add(system, &room(&taken), &mut open);
            if is_pointed && !done {
                // What's asked for goes over what isn't.
                let mut alone = Vec::new();
                let beside: Vec<Area> = card.into_iter().chain(self.buttons_at.get()).collect();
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

    /// Draw again soon while a popup fades or the list waits: the map's
    /// own clock is too slow for it.
    fn draw_soon(&mut self, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let now = now();
        let fade = |p: &Open| {
            let since = map.popup_since(p.system, now, cx)?;
            Some(steps_in(now - since))
        };
        let waits = self.resting.waiting.map(|_| 1);
        let soon = self.popups.iter().filter_map(fade).chain(waits).min();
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
            let (x, y) = open.area.0;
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
    fn look_up_pilots(&self, card: Option<&Popup>, window: &Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let side = (f32::from(size::POPUP_PICTURE) * window.scale_factor()).round() as u32;
        let open = self.popups.iter().map(|p| (&*p.popup, p.pointed));
        let shown: Vec<(&Popup, bool)> = card.map(|c| (c, true)).into_iter().chain(open).collect();
        let listed = self.listed.iter().filter(|_| map.listing);
        let tagged: Vec<u64> = listed.flat_map(|e| e.pilots()).take(TAGGED).collect();
        let pilots = &map.shared.pilots;
        let missing = (pilots.read(cx)).missing(Viewer::Map, &shown, &tagged, &map.settings, side);
        if let Some(missing) = missing {
            let pilots = pilots.clone();
            cx.defer(move |cx| pilots.update(cx, |p, cx| p.want(Viewer::Map, missing, cx)));
        }
    }

    fn scene(&self, t: &Tokens, cx: &gpui::App) -> Scene {
        let map = self.state.read(cx);
        let (data, mode) = (map.data, map.mode);
        let (status, intel, reach) = (map.status.clone(), map.intel.clone(), map.reach.clone());
        let (sites, filter) = (map.sites.clone(), map.settings.sites);
        let now = now();
        let notes = move |system: usize, all: bool| {
            let inputs = Inputs {
                data,
                status: &status,
                intel: &intel,
                reach: reach.as_ref().as_ref().map(|(from, reach)| (*from, reach)),
                sites: &sites,
                filter,
            };
            notes(mode, &inputs, system, all, now)
        };
        Scene {
            data,
            chart: map.chart.clone(),
            painted: map.painted.clone(),
            notes: Box::new(notes),
            notes_afar: mode == Mode::Mining,
            intel: map.intel.clone(),
            now,
            popups: self.popups.iter().map(|p| (p.system, p.area)).collect(),
            beside: (self.covered(map.lens.borrow().size, cx).into_iter())
                .chain(self.buttons_at.get())
                .collect(),
            origin: map.lens.borrow().origin,
            ships_around: map.settings.ships_around,
            positions: map.shared.intel.read(cx).positions.clone(),
            main: map.main(cx).map(|(name, _)| name),
            hovered: self.hovered.and_then(|s| map.chart.node(s)),
            picked: map.picked.and_then(|s| map.chart.node(s)),
            hovered_region: self.over_region,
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
        self.card = self.card_side(cx);
        (self.popups, self.left_out) = self.open_popups(cx);
        self.draw_soon(cx);
        self.details = self.details(cx);
        if self.details.is_none() {
            (self.over_rows, self.row) = (false, None);
        }
        let details = self.details.as_ref().map(|(_, details)| details.clone());
        self.look_up_pilots(details.as_deref(), window, cx);
        let lens = self.state.read(cx).lens.clone();
        let measured = lens.clone();
        let view = cx.entity_id();
        let scene = self.scene(&t, cx);
        let (shaped, on_top) = (self.shaped.clone(), self.on_top.clone());
        gpui::canvas(
            move |bounds, _, cx| {
                // The popups go by the map's size: again, now that it's
                // another one.
                let (w, h) = (bounds.size.width.into(), bounds.size.height.into());
                if measured.borrow().size != (w, h) {
                    measured.borrow_mut().size = (w, h);
                    cx.defer(move |cx| cx.notify(view));
                }
            },
            move |bounds, _, window, cx| scene.paint(&lens, &shaped, &on_top, bounds, window, cx),
        )
        .size_full()
        .into_any_element()
    }

    /// The names that matter most, the legend, the popups and the details.
    fn over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(window, cx);
        let details = self.details.as_ref().map(|(_, details)| details.clone());
        let list = self.history(&t, window, cx);
        let legend = self.legend(&t, cx);
        let buttons = self.buttons(&t, cx);
        let popups = self.popups(&t, window, cx);
        let card = self.card(details.as_deref(), &t, window, cx);
        let at_left = self.card.is_some_and(|card| card.at_left);
        let both = list.is_some() && card.is_some();
        let beside = (list.is_some() || card.is_some()).then(|| {
            // The details have what the list leaves them.
            let list = list.map(|d| d.when(both, |d| d.flex_none().max_h(relative(0.4))));
            div()
                .absolute()
                .top_0()
                .map(|d| if at_left { d.left_0() } else { d.right_0() })
                .h_full()
                .flex()
                .flex_col()
                .items_end()
                .gap(size::S8)
                .p(size::S8)
                .children(list)
                .children(card)
        });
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
            .when(frame::shows_ring(&self.focus, window), |d| {
                d.child(frame::edge_ring(color(t.border_primary)))
            })
            .children(legend)
            .child(buttons)
            .children(popups)
            .children(beside)
            .when(lost, |d| {
                let said = "Type a system above, or log a character in, to see what's around it.";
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
        self.settle_list(cx);
        // What had the keyboard is gone, such as a row of old intel.
        if window.focused(cx).is_none() {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        if std::mem::take(&mut self.to_choice) {
            let focus = self.which.focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let cursor = match (
            &self.drag,
            self.hovered.is_some() || self.over_region.is_some(),
        ) {
            (Some(drag), _) if !drag.is_click() => CursorStyle::ClosedHand,
            (_, true) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        };
        let all = || StyleRefinement::default().absolute().size_full();
        let chart = div()
            .id("chart")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .cursor(cursor)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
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
            .child(self.over.clone().cached(all()));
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
                    .child(self.search_box(&t, window, cx))
                    .child(self.list_button(&t, cx)),
            )
            .child(self.options(&t, cx))
            .when(self.options_open, |d| d.child(self.intel_options(&t, cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::window_key))
            .child(bar)
            .child(chart)
    }
}
