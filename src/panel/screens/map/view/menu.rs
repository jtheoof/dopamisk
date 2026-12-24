//! What a right click on a system opens, on the map, in the list over it and
//! on its card (docs/design.md, Context menu): its card, the routes in the
//! game, its name, an alert, and its pages.

use gpui::{point, px, ClipboardItem, Context, Pixels, Point, SharedString, Window};

use gpui_component::Icon;

use super::MapView;
use crate::alerts::docked::docks;
use crate::eve_data;
use crate::panel::kit::{icons, MenuItem};
use crate::panel::routes::{Goal, Goals, Routes, To};
use crate::panel::screens::map::own::Own;
use crate::panel::screens::map::{canvas, Map};
use crate::panel::screens::Shared;
use crate::panel_bridge::{self, UiRequest};
use crate::places::{stations, Place};
use crate::structures::kinds;

/// Where the system was that the menu is of.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum From {
    Map,
    List,
    Card,
}

/// Why a place is listed: the first of its reasons.
fn icon(place: &Place) -> Option<Icon> {
    match place {
        p if !p.home.is_empty() => Some(icons::HOME.into()),
        p if !p.clones.is_empty() => Some(icons::CHARACTERS.into()),
        p if p.items > 0 => Some(icons::ASSETS.into()),
        _ => None,
    }
}

/// What finds a place in a long list: its type, and its group's title, also
/// for one of them.
fn finds(kind: &str) -> SharedString {
    let title = kinds::GROUPS[kinds::of(kind).0].title;
    format!("{kind} {title} {}", title.replace("ies", "y")).into()
}

/// The system first, then the places there: those of my characters, then the
/// other structures that EVE's search found and the NPC stations, by kind.
fn goals(system: usize, shared: &Shared, cx: &gpui::App) -> To {
    let s = &eve_data::universe().systems[system];
    let positions = &shared.intel.read(cx).positions;
    let mine = (shared.places.read(cx).known).of(system, &docks(), positions);
    let left_out = &shared.config(cx).map.left_out_places;
    let found = shared.structures.read(cx).of(system);
    let there = |id: u64| mine.iter().any(|p| p.id == id);
    let mut kinds: Vec<Goals> = (kinds::GROUPS.iter())
        .map(|group| Goals {
            title: group.title,
            goals: Vec::new(),
        })
        .collect();
    let mut left = 0;
    for structure in found.iter().filter(|s| !there(s.id)) {
        let (group, kind) = kinds::of(&structure.kind);
        if kind.is_some_and(|kind| kinds::is_out(left_out, kind)) {
            left += 1;
            continue;
        }
        kinds[group].goals.push(Goal {
            id: structure.id,
            name: structure.name.clone().into(),
            icon: None,
            why: structure.kind.clone().into(),
            finds: finds(&structure.kind),
        });
    }
    let stations = stations(system, &mine);
    if kinds::is_out(left_out, kinds::STATIONS) {
        left += stations.len();
    } else {
        let stations = stations.into_iter().map(|(id, name)| Goal {
            id,
            name: name.into(),
            icon: None,
            why: Default::default(),
            finds: finds(kinds::STATIONS),
        });
        kinds[kinds::STATION_GROUP].goals.extend(stations);
    }
    if mine.is_empty() && kinds.iter().all(|k| k.goals.is_empty()) {
        return To::One(s.id.into());
    }
    let itself = Goal {
        id: s.id.into(),
        name: s.name.clone().into(),
        icon: Some(icons::SYSTEM.into()),
        why: "System".into(),
        finds: Default::default(),
    };
    // Why it's listed is said, so its type isn't: EVE's search tells it.
    let kind = |id: u64| match found.iter().find(|s| s.id == id) {
        Some(structure) => finds(&structure.kind),
        None => Default::default(),
    };
    let mine = mine.into_iter().map(|place| Goal {
        finds: kind(place.id),
        id: place.id,
        icon: icon(&place),
        why: place.why().into(),
        name: place.name.into(),
    });
    let first = [("", vec![itself]), ("Yours", mine.collect())];
    let first = first.map(|(title, goals)| Goals { title, goals });
    To::Several {
        groups: first.into_iter().chain(kinds).collect(),
        left_out: left,
    }
}

impl MapView {
    /// `by_key`: how high what it's under is, if it's by the keyboard.
    pub(super) fn open_menu(
        &mut self,
        system: usize,
        from: From,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let map = self.state.read(cx);
        let shared = map.shared.clone();
        let s = &map.data.systems[system];
        let (id, name) = (s.id, s.name.as_str());
        let alone = shared.status.read(cx).one_window;
        let alerted = shared.happened.read(cx).alerted(system).map(|e| e.id);

        let on_map = |show: fn(&mut Map, usize, &mut Context<Map>)| {
            let state = self.state.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |map, cx| show(map, system, cx));
            }
        };
        let info = match from {
            From::Card => Vec::new(),
            // Its card is there already.
            From::Map if map.picked == Some(system) => Vec::new(),
            From::Map => {
                let show = on_map(|map, system, cx| map.pick(Some(system), cx));
                vec![MenuItem::new("Show Info", show).icon(icons::ABOUT)]
            }
            From::List => {
                let show = on_map(Map::look_at);
                vec![MenuItem::new("Show on Map", show).icon(icons::MAP)]
            }
        };

        let places = shared.places.read(cx).known.clone();
        let here = places.known_in(system).iter();
        let assets = here.filter(|p| Own::Assets.is_at(p)).count() > 0 && !alone;
        let assets = assets.then(|| {
            MenuItem::new("Show Assets", move |_, _| {
                panel_bridge::request(UiRequest::ShowAssets(id));
            })
            .icon(icons::ASSETS)
        });
        let info: Vec<MenuItem> = info.into_iter().chain(assets).collect();

        let copied = name.to_string();
        let copy = MenuItem::new("Copy Name", move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        });
        let alert = match alerted {
            Some(entry) => MenuItem::new("Edit Alert", move |_, _| {
                panel_bridge::request(UiRequest::EditAlertOf(entry));
            })
            .icon(icons::EDIT),
            None => MenuItem::new("New Alert", move |_, _| {
                panel_bridge::request(UiRequest::NewAlertFor(id));
            })
            .icon(icons::ALERTS),
        };
        // Alone in its process, the map has no alerts.
        let alert = (!alone).then_some(alert);
        let mine = [copy.icon(icons::COPY)].into_iter().chain(alert).collect();

        let page = |url: String| move |_: &mut Window, cx: &mut gpui::App| cx.open_url(&url);
        let on_dotlan = format!(
            "https://evemaps.dotlan.net/system/{}",
            name.replace(' ', "_")
        );
        let on_zkill = format!("https://zkillboard.com/system/{id}/");
        let pages = vec![
            MenuItem::new("Open on Dotlan", page(on_dotlan)).icon(icons::PAGE),
            MenuItem::new("Open on zKillboard", page(on_zkill)).icon(icons::zkillboard()),
        ];

        shared.structures.update(cx, |s, cx| s.look(system, cx));
        let routes = Routes::open(&shared, window, cx);
        let make = move |cx: &gpui::App| {
            let to = goals(system, &shared, cx);
            let routes = routes.items(&to, cx);
            vec![info.clone(), routes, Vec::clone(&mine), pages.clone()]
        };
        self.menu_of = Some((system, from));
        self.menu
            .update(cx, |menu, cx| menu.open_live(make, at, by_key, window, cx));
        self.show_menu_of(cx);
    }

    /// The menu of the system picked, by the keyboard: at that system, if
    /// it's in sight.
    pub(super) fn open_menu_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let Some(system) = map.picked else { return };
        let lens = map.lens.borrow();
        let ((x, y), (w, h)) = (lens.origin, lens.size);
        let camera = lens.camera(&map.chart);
        let reach = canvas::REACH;
        let node = map.chart.node(system);
        let at = node.map(|node| camera.to_screen(map.chart.nodes[node].at, w, h));
        let at = at.filter(|&(left, top)| left >= 0.0 && top >= 0.0 && left <= w && top <= h);
        let (left, top) = at.unwrap_or((w / 2.0, h / 2.0));
        let at = point(px(x + left + reach), px(y + top + reach));
        drop(lens);
        let by_key = Some(px(reach * 2.0));
        self.open_menu(system, From::Map, at, by_key, window, cx);
    }

    /// The menu was opened or closed: what it's of is lit meanwhile.
    pub(super) fn show_menu_of(&mut self, cx: &mut Context<Self>) {
        if !self.menu.read(cx).is_open() {
            self.menu_of = None;
        }
        let in_list = self.menu_of.filter(|(_, from)| *from == From::List);
        if let Some((list, _)) = &self.list {
            let lit = in_list.map(|(system, _)| system);
            list.update(cx, |list, cx| list.set_menu_of(lit, cx));
        }
        cx.notify();
    }
}
