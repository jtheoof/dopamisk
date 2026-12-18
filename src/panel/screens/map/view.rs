//! The map's window: the tabs and the search, what systems are coloured
//! by, the chart, and over it the legend and the system picked.
//!
//! Drag or the arrows move the map, the wheel or + and - zoom, 0 shows
//! all of it, F follows the main, Escape lets go of the system picked,
//! Ctrl+F searches.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    canvas, deferred, div, prelude::*, Context, CursorStyle, Div, Entity, FocusHandle,
    Focusable as _, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollEvent, SharedString, Window,
};

use super::canvas::{Hit, Scene, Shaped};
use super::{Map, Shared, Tab, MOST_JUMPS};
use crate::clock::ago;
use crate::intel::positions::now;
use crate::map::chart::{Camera, Chart, Kind};
use crate::map::colors::{age_color, note, rounded_security, security_color, Inputs, Mode};
use crate::map::intel::Age;
use crate::map::jump_range::Ship;
use crate::map::search::{self, Found};
use crate::panel::kit::frame;
use crate::panel::kit::{
    column, icons, row, set_text, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown, HelpIcon,
    InputEvent, InputState, Note, Tabs, TextInput, Tip as _, Tone, Truncated,
};
use crate::panel::theme::{color, font, size, text, tokens};
use crate::panel::tokens::{Rgb, Tokens};

/// A press that moves less than this is a click, in pixels.
const CLICK: f32 = 4.0;
/// How far an arrow key moves the map, in pixels, and a key zooms it.
const STEP: f32 = 80.0;
const ZOOM: f32 = 1.25;
/// How far the wheel turns, in pixels, for the map to be e times bigger.
const WHEEL: f32 = 250.0;
const KEYS: &str = "Drag or the arrow keys move the map, the wheel or + and - zoom, \
    0 shows all of it. F follows your main, Ctrl+F searches, Esc closes a system's details. \
    Click a system for its details, or a region's name to open it.";
/// The most the search lists.
const RESULTS: usize = 10;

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

pub struct MapView {
    state: Entity<Map>,
    focus: FocusHandle,
    shaped: Rc<RefCell<Shaped>>,
    search: Entity<InputState>,
    results: Vec<Found>,
    /// The one Enter takes.
    result: usize,
    mode: Choices<Choice<Mode>>,
    ship: Choices<Choice<Ship>>,
    level: Choices<Choice<u8>>,
    jumps: Choices<Choice<u32>>,
    from: SystemField,
    around: SystemField,
    /// A system.
    hovered: Option<usize>,
    /// The region whose name the pointer is over.
    over_region: Option<u32>,
    drag: Option<Drag>,
    _subs: Vec<gpui::Subscription>,
}

impl MapView {
    pub fn new(
        state: Entity<Map>,
        _shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (mode, pick_mode) = Choices::new(window, cx, |view: &mut Self, mode, _, cx| {
            view.state.update(cx, |map, cx| map.set_mode(mode, cx))
        });
        let (ship, pick_ship) = Choices::new(window, cx, |view: &mut Self, ship, _, cx| {
            view.state.update(cx, |map, cx| map.set_ship(ship, cx))
        });
        let (level, pick_level) = Choices::new(window, cx, |view: &mut Self, level, _, cx| {
            (view.state).update(cx, |map, cx| map.set_calibration(level, cx))
        });
        let (jumps, pick_jumps) = Choices::new(window, cx, |view: &mut Self, jumps, _, cx| {
            (view.state).update(cx, |map, cx| map.set_nearby_jumps(jumps, cx))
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
        let mut view = MapView {
            state,
            focus,
            shaped: Rc::default(),
            search,
            results: Vec::new(),
            result: 0,
            mode,
            ship,
            level,
            jumps,
            from,
            around,
            hovered: None,
            over_region: None,
            drag: None,
            _subs: vec![
                pick_mode,
                pick_ship,
                pick_level,
                pick_jumps,
                type_from,
                type_around,
                typed,
                changed,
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
        let name = |system: Option<usize>| system.map_or("", |s| data.systems[s].name.as_str());
        let modes = choices(Mode::ALL, |m| m.name().into());
        self.mode.set(modes, Some(&mode), window, cx);
        let ships = choices(Ship::ALL, |s| s.name().into());
        self.ship.set(ships, Some(&ship), window, cx);
        let levels = choices((0..=5).rev(), |l| format!("Level {l}").into());
        self.level.set(levels, Some(&level), window, cx);
        let counts = choices(1..=MOST_JUMPS, |n| match n {
            1 => "1 jump".into(),
            n => format!("{n} jumps").into(),
        });
        self.jumps.set(counts, Some(&jumps), window, cx);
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
                let fitted = Camera::fit(chart, w, h).scale;
                Some(camera.zoom_at(factor, at, (w, h), fitted, chart))
            },
            cx,
        );
    }

    /// Ctrl+F, wherever the focus is.
    fn find_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.control && ev.keystroke.key == "f" {
            self.search.update(cx, |s, cx| s.focus(window, cx));
            cx.stop_propagation();
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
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
            "0" => self.look(|_, _, _| None, cx),
            "f" => {
                let follow = !self.state.read(cx).follow;
                self.state.update(cx, |map, cx| map.set_follow(follow, cx));
            }
            "escape" => self.state.update(cx, |map, cx| map.pick(None, cx)),
            _ => return,
        }
        cx.stop_propagation();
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
            self.drag = None;
        }
        if let Some(drag) = &mut self.drag {
            let by = ev.position - drag.last;
            let (dx, dy) = (f32::from(by.x), f32::from(by.y));
            drag.last = ev.position;
            drag.moved += dx.hypot(dy);
            self.look(|c, chart, _| Some(c.pan(dx, dy, chart)), cx);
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
    fn enter(&mut self, over: &bool, _: &mut Window, cx: &mut Context<Self>) {
        if !over {
            (self.hovered, self.over_region) = (None, None);
            cx.notify();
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
            .child(label("Colors"))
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
            .child(HelpIcon::new("keys", KEYS))
    }

    fn legend(&self, t: &Tokens, cx: &gpui::App) -> Option<Div> {
        let map = self.state.read(cx);
        let entry = |(ink, label): (gpui::Hsla, String)| {
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .child(swatch(ink))
                .child(label)
        };
        let said = map.painted.legend.iter();
        let mut entries: Vec<(gpui::Hsla, String)> = said
            .map(|(ink, label)| (color(Rgb(*ink)), label.clone()))
            .collect();
        let colors = !entries.is_empty();
        let mut intel = Vec::new();
        if !map.intel.is_empty() {
            let age = |age, label: &str| (color(Rgb(age_color(age))), label.to_string());
            intel.push(age(Age::New, "Intel, last minute"));
            intel.push(age(Age::Recent, "Intel, last 5 minutes"));
            intel.push(age(Age::Old, "Older intel"));
            intel.push((color(t.positive), "Reported clear".into()));
        }
        let missing = match (map.mode, colors) {
            (_, true) => None,
            (Mode::JumpRange, _) => Some("Type a system to jump from"),
            (Mode::Sovereignty, _) if map.status.holders.is_some() => Some("Nobody holds these"),
            _ if map.is_waiting() && map.timer.is_asking() => Some("Asking EVE's servers…"),
            _ if map.is_waiting() => Some("EVE's servers don't answer. Trying again soon."),
            _ => None,
        };
        if entries.is_empty() && intel.is_empty() && missing.is_none() {
            return None;
        }
        let list = column(size::S2)
            .absolute()
            .left(size::S8)
            .bottom(size::S8)
            .p(size::S8)
            .bg(color(t.map_background).opacity(0.8))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .children(entries.drain(..).map(entry))
            .children(missing.map(|said| div().text_color(color(t.text_secondary)).child(said)))
            .when(colors && !intel.is_empty(), |d| d.child(div().h(size::S4)))
            .children(intel.into_iter().map(entry));
        Some(list)
    }

    /// What's known of the system picked, and where to go from it.
    fn card(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Div> {
        let map = self.state.read(cx);
        let picked = map.picked?;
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
            facts.push(fact("Ship and Pod Kills", a.kills.to_string()));
            facts.push(fact("NPC Kills", a.npc_kills.to_string()));
        }
        if let Some(holder) = map.status.holders.as_ref().and_then(|h| h.get(&picked)) {
            if let Some(name) = map.status.names.get(holder) {
                facts.push(fact("Held By", name.clone()));
            }
        }
        let heard = map.intel.get(&picked).map(|intel| {
            let when = ago(now() - intel.time);
            let (said, ink) = match intel.clear {
                true => (format!("Reported clear {when} ago"), t.positive),
                false => (
                    format!("Intel, {when} ago"),
                    Rgb(age_color(intel.age(now()))),
                ),
            };
            column(size::S2)
                .text_size(text::BODY)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(size::S8)
                        .child(swatch(color(ink)))
                        .child(said),
                )
                .children(
                    intel
                        .lines
                        .iter()
                        .cloned()
                        .map(|l| Note::new(l, Tone::Normal).dense()),
                )
        });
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
        let card = column(size::S8)
            .id("card")
            // As tall as there's room for.
            .max_h_full()
            .overflow_y_scroll()
            .w(size::MAP_CARD)
            .p(size::S12)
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
                    .gap(size::S8)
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
                        Button::icon_only("unpick", icons::REMOVE, "Close").on_click(cx.listener(
                            |view, _, _, cx| view.state.update(cx, |map, cx| map.pick(None, cx)),
                        )),
                    ),
            )
            .children(heard)
            .child(column(size::S2).children(facts))
            .child(buttons);
        let place = div()
            .absolute()
            .top_0()
            .right_0()
            .h_full()
            .p(size::S8)
            .child(card);
        Some(place)
    }

    fn scene(&self, t: &Tokens, cx: &gpui::App) -> Scene {
        let map = self.state.read(cx);
        let (data, mode) = (map.data, map.mode);
        let (status, intel, reach) = (map.status.clone(), map.intel.clone(), map.reach.clone());
        let notes = move |system: usize| {
            let inputs = Inputs {
                data,
                status: &status,
                intel: &intel,
                reach: reach.as_ref().as_ref().map(|(from, reach)| (*from, reach)),
            };
            note(mode, &inputs, system)
        };
        Scene {
            data,
            chart: map.chart.clone(),
            painted: map.painted.clone(),
            notes: Box::new(notes),
            intel: map.intel.clone(),
            now: now(),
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
}

impl Render for MapView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let map = self.state.read(cx);
        let lost = map.tab == Tab::Nearby && map.centre().is_none();
        let lens = map.lens.clone();
        let scene = self.scene(&t, cx);
        let shaped = self.shaped.clone();
        let cursor = match (
            &self.drag,
            self.hovered.is_some() || self.over_region.is_some(),
        ) {
            (Some(drag), _) if !drag.is_click() => CursorStyle::ClosedHand,
            (_, true) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        };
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
                cx.listener(|view, _, _, _| view.drag = None),
            )
            .on_scroll(cx.listener(Self::wheel))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| scene.paint(&lens, &shaped, bounds, window, cx),
                )
                .size_full(),
            )
            .when(frame::shows_ring(&self.focus, window), |d| {
                d.child(frame::edge_ring(color(t.border_primary)))
            })
            .children(self.legend(&t, cx))
            .children(self.card(&t, cx))
            .when(lost, |d| {
                let said = "Type a system above, or log a character in, to see what's around it.";
                d.child(
                    div()
                        .absolute()
                        .top(size::S8)
                        .left(size::S8)
                        .child(Note::new(said, Tone::Secondary)),
                )
            });
        let bar = column(size::S8)
            .flex_none()
            .px(size::S12)
            .pb(size::S8)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S12)
                    .child(div().flex_1().min_w_0().child(self.tabs(cx)))
                    .child(self.search_box(&t, window, cx)),
            )
            .child(self.options(&t, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::find_key))
            .child(bar)
            .child(chart)
    }
}
