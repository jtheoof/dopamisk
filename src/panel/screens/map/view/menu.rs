//! What a right click on a system opens, on the map, in the list over it and
//! on its card (docs/design.md, Context menu): its card, the routes in the
//! game, its name, an alert, and its pages.

use gpui::{point, px, ClipboardItem, Context, Pixels, Point, SharedString, Window};

use super::MapView;
use crate::alerts::docked::docks;
use crate::eve_data;
use crate::panel::kit::{glyphs, icons, Groups, MenuItem};
use crate::panel::routes::{Goal, Goals, Routes, To};
use crate::panel::screens::map::own::Own;
use crate::panel::screens::map::{canvas, Map, Tab};
use crate::panel::screens::Shared;
use crate::panel_bridge::{self, UiRequest};
use crate::places::{stations, Place};
use crate::structures::{self, kinds, Structure};

/// Where the system was that the menu is of.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum From {
    Map,
    List,
    Card,
}

/// What finds a place in a long list: its type, and its group's title, also
/// for one of them.
fn finds(kind: &str) -> SharedString {
    let title = kinds::GROUPS[kinds::of(kind).0].title;
    format!("{kind} {title} {}", title.replace("ies", "y")).into()
}

/// The places in a system by kind, mine among them, and how many the map's
/// options leave out: none of `mine`. `asked`: EVE may still tell more.
fn places(
    system: usize,
    mine: &[Place],
    found: &[Structure],
    left_out: &[String],
    asked: bool,
) -> (Vec<Goals>, usize) {
    let mut kinds: Vec<Goals> = (kinds::GROUPS.iter())
        .map(|group| Goals {
            title: group.title,
            goals: Vec::new(),
        })
        .collect();
    let mut left = 0;
    let stations = stations(system);
    let own = |id: u64| mine.iter().find(|p| p.id == id);
    let marks = |own: Option<&Place>| {
        let marks = Own::ALL
            .into_iter()
            .filter(|m| own.is_some_and(|p| m.is_at(p)));
        marks.map(|m| m.picture().1).collect()
    };
    let why = |own: Option<&Place>| own.map(Place::why).unwrap_or_default();

    // Those EVE's search didn't find may be known from the assets or clones,
    // but one that's only docked in has no name to list it by.
    let known = |p: &&Place| {
        let found = found.iter().any(|s| s.id == p.id);
        !found && !p.name.is_empty() && !stations.iter().any(|(id, _)| *id == p.id)
    };
    let others = mine.iter().filter(known).map(|p| (p.id, &p.name, None));
    let found = found.iter().map(|s| (s.id, &s.name, Some(s.kind.as_str())));
    let mut structures: Vec<_> = found.chain(others).collect();
    structures.sort_by_cached_key(|(id, name, _)| (name.to_lowercase(), *id));
    for (id, name, kind) in structures {
        let own = own(id);
        // What was kept comes first, or it would move once EVE answers.
        let kind = own.and_then(|p| p.kind).or(kind);
        let (group, known) = kinds::of(kind.unwrap_or_default());
        if own.is_none() && known.is_some_and(|kind| kinds::is_out(left_out, kind)) {
            left += 1;
            continue;
        }
        // While it may still come, none beats the wrong one.
        let kind = kind.or((!asked).then_some(structures::UNKNOWN));
        kinds[group].goals.push(Goal {
            id,
            system: Some(system),
            name: name.clone().into(),
            icon: kind.map(glyphs::of),
            marks: marks(own),
            kind: kind.unwrap_or_default().to_string().into(),
            why: why(own).into(),
            finds: kind.map(finds).unwrap_or_default(),
        });
    }

    let out = kinds::is_out(left_out, kinds::STATIONS);
    for (id, name) in stations {
        let own = own(id);
        if own.is_none() && out {
            left += 1;
            continue;
        }
        kinds[kinds::STATION_GROUP].goals.push(Goal {
            id,
            system: Some(system),
            name: name.into(),
            icon: Some(glyphs::of(kinds::STATIONS)),
            marks: marks(own),
            kind: Default::default(),
            why: match why(own) {
                why if why.is_empty() => why.into(),
                why => format!("NPC Station · {why}").into(),
            },
            finds: finds(kinds::STATIONS),
        });
    }
    (kinds, left)
}

/// The system first, then the places there by kind.
fn goals(system: usize, shared: &Shared, cx: &gpui::App) -> To {
    let s = &eve_data::universe().systems[system];
    // Who logged out is still docked there.
    let last = &shared.intel.read(cx).last_places;
    let mine = (shared.places.read(cx).known).of(system, &docks(), last);
    let left_out = &shared.config(cx).map.left_out_places;
    let structures = shared.structures.read(cx);
    let (found, asked) = (structures.of(system), structures.is_asked(system));
    let (kinds, left_out) = places(system, &mine, &found, left_out, asked);
    let itself = Goal::new(s.id.into(), Some(system), s.name.clone(), kinds::SYSTEM);
    let first = Goals {
        title: "",
        goals: vec![itself],
    };
    To::Places {
        groups: [first].into_iter().chain(kinds).collect(),
        left_out,
    }
}

/// The menu of a system in any window: `info` first, which shows more of it,
/// then all that's the same everywhere. Made again whenever it's drawn anew.
pub(in crate::panel::screens) fn of_system(
    shared: &Shared,
    system: usize,
    info: Vec<MenuItem>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> impl Fn(&gpui::App) -> Groups {
    shared.structures.update(cx, |s, cx| s.look(system, cx));
    of_system_unasked(shared, system, info, window, cx)
}

/// The same with the structures that are known already: EVE isn't asked for
/// more, and the system isn't kept on disk with what it says.
pub(in crate::panel::screens) fn of_system_unasked(
    shared: &Shared,
    system: usize,
    info: Vec<MenuItem>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> impl Fn(&gpui::App) -> Groups {
    let s = &eve_data::universe().systems[system];
    let (id, name) = (s.id, s.name.as_str());
    let alone = shared.status.read(cx).one_window;
    let alerted = shared.happened.read(cx).alerted(system).map(|e| e.id);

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

    let routes = Routes::open(shared, window, cx);
    let shared = shared.clone();
    move |cx: &gpui::App| {
        let to = goals(system, &shared, cx);
        let routes = routes.items(&to, cx);
        vec![info.clone(), routes, Vec::clone(&mine), pages.clone()]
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
        let on_map = |show: fn(&mut Map, usize, &mut Context<Map>)| {
            let state = self.state.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |map, cx| show(map, system, cx));
            }
        };
        let info = match from {
            From::Card if map.chart.kind == map.around(system) => Vec::new(),
            From::Card => {
                let show = on_map(|map, system, cx| {
                    map.open(Tab::Nearby, cx);
                    map.set_around(Some(system), cx);
                });
                vec![MenuItem::new("Nearby", show).icon(icons::GAME_MAP)]
            }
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

        // A click on the card's shows it on the map.
        let holder = map.head(system, cx).holder.filter(|_| from == From::Card);
        let holder = holder.and_then(|(holder, name)| holder.on_dotlan(&name));
        let holder = holder.map(|url| {
            let open = move |_: &mut Window, cx: &mut gpui::App| cx.open_url(&url);
            MenuItem::new("Open Holder on Dotlan", open).icon(icons::PAGE)
        });
        let make = of_system(&shared, system, info, window, cx);
        let make = move |cx: &gpui::App| {
            let mut groups = make(cx);
            if let Some(pages) = groups.last_mut() {
                // After the system's own page there.
                pages.splice(1..1, holder.clone());
            }
            groups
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
        // Among the regions no system is in sight.
        let picked = map.picked.filter(|_| !map.is_away());
        let Some(system) = picked else { return };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn my_places_are_among_those_of_their_kind() {
        let jita = eve_data::universe().find("Jita").unwrap();
        let mine = |id, name: &str, kind, items| Place {
            id,
            name: name.into(),
            kind,
            items,
            ..Place::default()
        };
        let mut home = mine(60003760, "Unused", None, 3);
        home.home = vec!["Ana Prime".into()];
        home.clones = vec!["Ana Prime".into(), "Ben Sample".into()];
        home.clone_count = 2;
        // Only the search has its name, or nobody.
        let docked = |id| Place {
            docked: vec!["Ana Prime".into()],
            ..mine(id, "", None, 0)
        };
        let mine = [
            home,
            mine(1, "Middle Fort", Some("Fortizar"), 70),
            docked(4),
            docked(6),
            mine(5, "Not Told Yet", None, 1),
        ];
        let found = |id, name: &str, kind: &str| Structure {
            id,
            name: name.into(),
            kind: kind.into(),
        };
        let found = [
            found(2, "A Fort", "Fortizar"),
            found(4, "Docked Only", "Raitaru"),
            found(3, "Zed Fort", "Astrahus"),
        ];
        let named = |group: &Goals| -> Vec<String> {
            group.goals.iter().map(|g| g.name.to_string()).collect()
        };

        let (kinds, left) = places(jita, &mine, &found, &[], true);
        assert_eq!(left, 0);
        assert_eq!(named(&kinds[0]), ["A Fort", "Middle Fort", "Zed Fort"]);
        let fort = &kinds[0].goals[1];
        assert_eq!((&fort.kind[..], &fort.why[..]), ("Fortizar", "70 items"));
        assert_eq!(fort.marks, [Own::Assets.picture().1]);
        assert!(kinds[0].goals[0].marks.is_empty());
        let docked = &kinds[1].goals[0];
        assert_eq!((&docked.why[..], docked.marks.len()), ("Docked", 0));
        assert_eq!(named(&kinds[kinds::OTHERS]), ["Not Told Yet"]);
        let unknown = &kinds[kinds::OTHERS].goals[0];
        assert!(unknown.icon.is_none() && unknown.kind.is_empty());
        let stations = &kinds[kinds::STATION_GROUP].goals;
        assert_eq!(stations.len(), super::stations(jita).len(), "each once");
        let home = stations.iter().find(|g| g.id == 60003760).unwrap();
        assert_eq!(home.why, "NPC Station · Home station · 2 clones · 3 items");
        assert_eq!(home.marks.len(), 3);

        // Mine are never left out. And EVE has no more to say.
        let out = ["Fortizar", "Raitaru", kinds::STATIONS].map(String::from);
        let (kinds, left) = places(jita, &mine, &found, &out, false);
        assert_eq!(left, 1 + stations.len() - 1);
        assert_eq!(named(&kinds[0]), ["Middle Fort", "Zed Fort"]);
        assert_eq!(named(&kinds[1]), ["Docked Only"]);
        assert_eq!(kinds[kinds::OTHERS].goals[0].kind, structures::UNKNOWN);
        assert_eq!(kinds[kinds::STATION_GROUP].goals.len(), 1);
    }
}
