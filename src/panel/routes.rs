//! What a menu has for the routes in the game: Set Destination, Add
//! Waypoint and Clear Route, and whose routes those change. That's one
//! choice for all of Dopamisk, kept in config.toml as names; with none it's
//! everyone who has a client open. Only a click sends anything (see
//! `crate::waypoint`).

use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, Context, Entity, RenderImage, SharedString, Subscription, Window};
use gpui_component::Icon;

use super::app::show_screen;
use super::kit::{glyphs, icons, ContextMenu, Face, MenuItem, Switch};
use super::lineup::Order;
use super::pilots::{Drawn, Known as Pilots, Viewer};
use super::screens::Shared;
use super::theme::size;
use crate::eve_data;
use crate::eve_focus;
use crate::eve_login::{Known, Login, Problem, Use};
use crate::pilots::pictures::Picture;
use crate::structures::kinds;
use crate::waypoint::{Ask, Routed, Way};

const NO_CLIENT: &str = "No client open";

/// Somebody a route could be set for.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    name: String,
    /// None if they aren't logged in.
    id: Option<u64>,
    on: bool,
    /// Why it can't be done for them now.
    cant: Option<&'static str>,
    /// The index of the system they're in.
    system: Option<usize>,
}

/// Whose routes, of those in the game.
#[derive(Debug, Clone, PartialEq)]
struct Crew {
    everyone: bool,
    /// Who has a client open, or everyone there is while that isn't known.
    lines: Vec<Line>,
    /// Everyone who's ticked, by name, in the game or not.
    ticked: Vec<String>,
    main: Option<String>,
    /// The character being flown, if that's known.
    flown: Option<String>,
}

impl Crew {
    /// `clients`: who has one open, if that's known. `order`: all by name, as
    /// the Characters page has them. `chosen`: by name, or everyone.
    fn new(
        logins: &[Login],
        clients: Option<&[String]>,
        order: &Order,
        chosen: Option<&[String]>,
        main: Option<&str>,
        positions: &[(String, usize)],
    ) -> Crew {
        let has = |all: &[String], name: &str| all.iter().any(|n| n.eq_ignore_ascii_case(name));
        let logged_in = |name: &str| logins.iter().any(|l| l.name.eq_ignore_ascii_case(name));
        let line = |name: &str, login: Option<&Login>| {
            let cant = match login {
                None => Some("Not logged in"),
                Some(login) if !login.allows(Use::Waypoints) => Some("Log in again"),
                _ => None,
            };
            let there = |p: &&(String, usize)| p.0.eq_ignore_ascii_case(name);
            Line {
                name: name.to_string(),
                id: login.map(|l| l.id),
                on: chosen.is_none_or(|chosen| has(chosen, name)),
                cant,
                system: positions.iter().find(there).map(|(_, system)| *system),
            }
        };
        // With one login there's nothing to choose.
        let others = clients.filter(|_| logins.len() > 1).unwrap_or_default();
        let others = others.iter().filter(|name| !logged_in(name));
        let mut lines: Vec<Line> = (logins.iter().map(|l| line(&l.name, Some(l))))
            .chain(others.map(|name| line(name, None)))
            .collect();
        order.sort(&mut lines, |l| &l.name);
        let ticked = match chosen {
            Some(chosen) => chosen.to_vec(),
            None => lines.iter().map(|l| l.name.clone()).collect(),
        };
        // Their ticks count again once they're back.
        lines.retain(|l| clients.is_none_or(|all| has(all, &l.name)));
        Crew {
            everyone: chosen.is_none(),
            lines,
            ticked,
            main: main.map(str::to_string),
            flown: None,
        }
    }

    fn flown(mut self, flown: Option<String>) -> Crew {
        self.flown = flown;
        self
    }

    /// Those it's sent for now: whoever is shown in colour.
    fn going(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|l| l.on && l.cant.is_none())
    }

    /// Those of them whom Dopamisk sent a route.
    fn with_route(&self, routed: &Routed) -> Vec<&Line> {
        self.going().filter(|l| routed.has(&l.name)).collect()
    }

    /// By name. If it can't be done for anybody, those it's said of then.
    fn who(&self) -> Vec<String> {
        if let [only] = &self.lines[..] {
            return vec![only.name.clone()];
        }
        let going: Vec<String> = self.going().map(|l| l.name.clone()).collect();
        match going.is_empty() {
            true => self.ticked.clone(),
            false => going,
        }
    }

    /// The only one in the game, who's meant without a tick: to be shown.
    fn unticked(&self) -> Option<&Line> {
        match &self.lines[..] {
            [only] if !only.on => Some(only),
            _ => None,
        }
    }

    /// Whether there's somebody to choose.
    fn is_choice(&self) -> bool {
        self.lines.len() > 1
    }

    /// Why nothing can be sent, if nothing can.
    fn cant(&self) -> Option<&'static str> {
        if self.lines.is_empty() {
            return Some(NO_CLIENT);
        }
        if self.lines.iter().any(|l| l.cant.is_none()) {
            // The only one there is has no tick.
            let goes = !self.is_choice() || self.going().next().is_some();
            return (!goes).then_some(NOBODY);
        }
        let first = self.lines[0].cant;
        match self.lines.iter().all(|l| l.cant == first) {
            true => first,
            false => Some("Nobody can now"),
        }
    }

    /// What's chosen once one of them is ticked, or isn't any more. Without
    /// one, everyone is no more: the others are left. Ticking the last isn't
    /// everyone either, or who logs in later would be with them.
    fn switched(&self, name: &str, on: bool) -> Vec<String> {
        let others = |n: &&String| !n.eq_ignore_ascii_case(name);
        let mut chosen: Vec<String> = self.ticked.iter().filter(others).cloned().collect();
        if on {
            chosen.push(name.to_string());
        }
        chosen
    }

    /// The same of everyone, or nobody.
    fn everyone(&self, on: bool) -> Option<Vec<String>> {
        (!on).then(Vec::new)
    }

    /// Whether all are ticked that can be, one by one or not.
    fn is_all(&self) -> bool {
        self.everyone
            || (self.cant().is_none() && self.lines.iter().all(|l| l.on || l.cant.is_some()))
    }

    /// Whether they're the only one ticked, also of those not in the game.
    fn is_only(&self, name: &str) -> bool {
        !self.everyone && matches!(&self.ticked[..], [one] if one.eq_ignore_ascii_case(name))
    }

    /// Whom the button for the one that's flown is for: them, or else the
    /// main, or else the first, of those it can be done for.
    fn flying(&self) -> Option<&Line> {
        let can = || self.lines.iter().filter(|l| l.cant.is_none());
        let one = |who: &Option<String>| {
            let who = who.as_deref()?;
            can().find(|l| l.name.eq_ignore_ascii_case(who))
        };
        one(&self.flown)
            .or_else(|| one(&self.main))
            .or_else(|| can().next())
            .or(self.lines.first())
    }

    /// What's chosen with it: nobody, not everyone, if they have all gone.
    fn only_flying(&self) -> Vec<String> {
        self.flying().map(|l| l.name.clone()).into_iter().collect()
    }
}

/// A place a route can lead to.
#[derive(Clone)]
pub struct Goal {
    pub id: u64,
    /// The index of the system it's in, if that's known.
    pub system: Option<usize>,
    pub name: SharedString,
    pub icon: Option<Icon>,
    /// What of mine is there, as small icons after its name.
    pub marks: Vec<&'static [u8]>,
    /// Its type, at its right.
    pub kind: SharedString,
    /// What of mine is there, in words, for its tooltip.
    pub why: SharedString,
    /// Words that find it in a long list, though it doesn't say them.
    pub finds: SharedString,
}

impl Goal {
    /// `kind`: [`kinds::SYSTEM`], [`kinds::STATIONS`] or a structure's type.
    pub fn new(id: u64, system: Option<usize>, name: impl Into<SharedString>, kind: &str) -> Goal {
        let (icon, kind) = match kind {
            kinds::SYSTEM => (icons::SYSTEM.into(), kind),
            // Its name says it.
            kinds::STATIONS => (glyphs::of(kind), ""),
            _ => (glyphs::of(kind), kind),
        };
        Goal {
            id,
            system,
            name: name.into(),
            icon: Some(icon),
            marks: Vec::new(),
            kind: kind.to_string().into(),
            why: SharedString::default(),
            finds: SharedString::default(),
        }
    }
}

/// Where a menu's routes lead.
#[derive(Clone)]
pub enum To {
    /// EVE couldn't know the place.
    Nowhere,
    Places {
        groups: Vec<Goals>,
        /// How many more places the map's options leave out.
        left_out: usize,
    },
}

impl To {
    pub fn one(goal: Goal) -> To {
        let goals = vec![goal];
        To::Places {
            groups: vec![Goals { title: "", goals }],
            left_out: 0,
        }
    }
}

/// Some of the places in a list.
#[derive(Clone)]
pub struct Goals {
    /// What they are, in a list long enough to need it.
    pub title: &'static str,
    pub goals: Vec<Goal>,
}

/// A list with more places than this, but the system, has titles and a field
/// to filter it.
const LONG: usize = 8;

/// What's at the right of a place while there's nobody to send it for.
const NOBODY: &str = "Nobody ticked";

/// In the tooltip of somebody who can be ticked.
const ONLY: &str = "Alt+Click: only this one";

/// The items for one menu, from when it opens.
#[derive(Clone)]
pub struct Routes {
    shared: Shared,
    /// How many pixels a side the portraits have.
    side: u32,
}

/// Whom it's for changes as the menu is open: portraits come, and it's found
/// out who is in the game. That waits while something is lit in a submenu.
pub fn keep_up<V: 'static>(
    menu: &Entity<ContextMenu>,
    shared: &Shared,
    cx: &mut Context<V>,
) -> Subscription {
    let on = |cx: &mut App, menu: &Entity<ContextMenu>| {
        if menu.read(cx).is_open() {
            menu.update(cx, |menu, cx| menu.renew(cx));
        }
    };
    let (one, two, three, four) = (menu.clone(), menu.clone(), menu.clone(), menu.clone());
    let waypoints = shared.waypoints.clone();
    let look = move |cx: &mut App, menu: &Entity<ContextMenu>| {
        let (there, now) = (menu.read(cx), waypoints.read(cx));
        if there.is_open() && !there.is_in_submenu() && now.in_menu != now.clients {
            waypoints.update(cx, |w, _| w.in_menu.clone_from(&w.clients));
            menu.update(cx, |menu, cx| menu.renew(cx));
        }
    };
    let left = look.clone();
    Subscription::join(
        Subscription::join(
            Subscription::join(
                cx.observe(&shared.waypoints, move |_, _, cx| {
                    look(cx, &one);
                    // Who has a route may be another now.
                    on(cx, &one);
                }),
                cx.observe(menu, move |_, menu, cx| left(cx, &menu)),
            ),
            cx.observe(&shared.structures, move |_, _, cx| on(cx, &four)),
        ),
        Subscription::join(
            cx.observe(&shared.pilots, move |_, _: Entity<Pilots>, cx| on(cx, &two)),
            cx.observe(&shared.logins, move |_, _, cx| on(cx, &three)),
        ),
    )
}

impl Routes {
    /// For a menu that opens now. Who is in the game joins it once that's
    /// looked up.
    pub fn open(shared: &Shared, window: &Window, cx: &mut App) -> Routes {
        shared.waypoints.update(cx, |w, cx| w.look(cx)).detach();
        Routes::known(shared, window, cx)
    }

    /// `then` once it's looked up who is in the game: it depends on that what
    /// a button does.
    pub fn looked_up(
        shared: &Shared,
        window: &Window,
        cx: &mut App,
        then: impl FnOnce(Routes, &mut Window, &mut App) + 'static,
    ) {
        let looked = shared.waypoints.update(cx, |w, cx| w.look(cx));
        let shared = shared.clone();
        window
            .spawn(cx, async move |cx| {
                looked.await;
                let _ = cx.update(|window, cx| {
                    let routes = Routes::known(&shared, window, cx);
                    then(routes, window, cx);
                });
            })
            .detach();
    }

    fn known(shared: &Shared, window: &Window, cx: &mut App) -> Routes {
        let order = shared.lineup.read(cx).order.clone();
        shared.waypoints.update(cx, |w, _| {
            w.in_menu.clone_from(&w.clients);
            w.order_in_menu = order;
        });
        let side = f32::from(size::MENU_FACE) * window.scale_factor();
        let routes = Routes {
            shared: shared.clone(),
            side: side.round() as u32,
        };
        let logins = shared.logins.read(cx).known.logins();
        let pictures = logins.iter().map(|l| (Picture::Pilot(l.id), routes.side));
        let pictures: Vec<_> = pictures.collect();
        shared.pilots.update(cx, |known, cx| {
            known.open(Viewer::Routes, cx);
            if let Some(missing) = known.missing_pictures(Viewer::Routes, pictures) {
                known.want(Viewer::Routes, missing, cx);
            }
        });
        routes
    }

    fn crew(&self, cx: &App) -> Crew {
        let waypoints = self.shared.waypoints.read(cx);
        crew(
            &self.shared,
            &waypoints.in_menu,
            &waypoints.order_in_menu,
            cx,
        )
    }

    fn choose(&self, chosen: Option<Vec<String>>, cx: &mut App) {
        (self.shared).edit(cx, move |c| c.route_characters.clone_from(&chosen));
    }

    /// `end`: the index of the system it leads to, if that's known.
    fn item(&self, label: impl Into<SharedString>, way: Way, end: Option<usize>) -> MenuItem {
        let routes = self.clone();
        MenuItem::new(label, move |_, cx| routes.send(way, end, cx))
    }

    /// Whether there's somebody to choose: if not, a button for one place can
    /// do it at once.
    pub fn is_choice(&self, cx: &App) -> bool {
        self.crew(cx).is_choice()
    }

    /// What an item does, for a button.
    pub fn send(&self, way: Way, end: Option<usize>, cx: &mut App) {
        let who = self.crew(cx).who();
        let positions = self.shared.intel.read(cx).positions.to_vec();
        let ask = Ask {
            way,
            end,
            who,
            positions,
        };
        (self.shared.waypoints).update(cx, |w, cx| w.send(ask, cx));
    }

    /// `label` for where it leads: at once with one place and nobody to choose,
    /// or else a list, under the characters if there are several.
    fn to(
        &self,
        label: &'static str,
        to: &To,
        way: fn(u64) -> Way,
        crew: &Crew,
        cx: &App,
    ) -> MenuItem {
        let To::Places { groups, left_out } = to else {
            return MenuItem::new(label, |_, _| {}).disabled(true);
        };
        let mut goals = groups.iter().flat_map(|g| &g.goals);
        let first = goals.next().map(|goal| (goal.id, goal.system));
        let all = goals.count() + 1;
        let choice = crew.is_choice();
        if let (Some((id, end)), 1, false) = (first, all, choice) {
            return self.item(label, way(id), end);
        }
        let cant = crew.cant().filter(|_| choice);
        let goal = |goal: &Goal| {
            let item = self.item(goal.name.clone(), way(goal.id), goal.system);
            let item = item.id(goal.id);
            let item = item.right(goal.kind.clone()).finds(goal.finds.clone());
            let item = item.marks(goal.marks.clone()).more(goal.why.clone());
            let item = match &goal.icon {
                Some(icon) => item.icon(icon.clone()),
                None => item,
            };
            // The first says it for them all.
            match first.is_some_and(|(id, _)| goal.id == id) && choice {
                true => item.room_for(NOBODY).blocked(cant),
                false => item.disabled(cant.is_some()),
            }
        };
        let long = all > LONG + 1;
        let left_out = (*left_out > 0)
            .then(|| MenuItem::note(format!("{left_out} left out by Places in Menus")));
        let characters = choice.then(|| self.characters(crew, cx));
        let groups = groups.iter().filter(|g| !g.goals.is_empty()).map(|g| {
            let title = long && !g.title.is_empty();
            let title = title.then(|| MenuItem::heading(g.title));
            title.into_iter().chain(g.goals.iter().map(goal)).collect()
        });
        let groups = [characters.into_iter().collect()].into_iter().chain(groups);
        let groups = groups.chain([left_out.into_iter().collect()]);
        MenuItem::submenu_of(label, groups.collect()).filtered(long)
    }

    /// What can be done with routes that lead there, and for whom.
    pub fn items(&self, to: &To, cx: &App) -> Vec<MenuItem> {
        let known = &self.shared.logins.read(cx).known;
        let nobody = known.logins().is_empty();
        let crew = self.crew(cx);
        let cant = crew.cant().filter(|_| !nobody);
        // Alone in its process, a window has no settings to log in on.
        let alone = self.shared.status.read(cx).one_window;
        let cant = cant.or((nobody && alone).then_some(match known {
            Known::Read(_) => "Not logged in",
            _ => "No logins read",
        }));
        let ready = |item: MenuItem| item.disabled(nobody && !alone).blocked(cant);
        let lead = |label, way| {
            let item = self.to(label, to, way, &crew, cx);
            // It opens all the same, for somebody to be ticked there.
            match crew.is_choice() {
                true => item,
                false => ready(item),
            }
        };
        let people = |item: MenuItem, says: String, who: &[&Line]| {
            let faces = who.iter().map(|l| self.portrait(l.id?, cx)).collect();
            item.people(says, faces, crew.lines.len())
        };
        let whose = |item: MenuItem| match crew.unticked() {
            Some(only) => people(item, only.name.clone(), &[only]),
            None => item,
        };
        let routed = &self.shared.waypoints.read(cx).routed;
        let clear = self.item("Clear Route", Way::Clear, None);
        let clear = match crew.is_choice() {
            true => {
                let who = crew.with_route(routed);
                people(clear, route_sent(&who), &who).room_for(NOBODY)
            }
            false => whose(clear),
        };
        let set = lead("Set Destination", Way::Set as fn(u64) -> Way);
        let mut items = vec![
            whose(set).icon(icons::DESTINATION),
            whose(lead("Add Waypoint", Way::Add)),
            ready(clear),
        ];
        let lacks = crew.lines.iter().any(|l| l.cant.is_some());
        if (nobody || lacks) && !alone {
            items.push(log_in(known));
        }
        items
    }

    /// Has `chosen` say who's ticked then, of those ticked at the click.
    fn switch(&self, chosen: impl Fn(&Crew, bool) -> Option<Vec<String>> + 'static) -> Switch {
        let routes = self.clone();
        Rc::new(move |on, _, cx| routes.choose(chosen(&routes.crew(cx), on), cx))
    }

    /// Those in the game, to tick.
    fn characters(&self, crew: &Crew, cx: &App) -> MenuItem {
        let everyone = Face {
            name: "Everyone in the Game".into(),
            more: SharedString::default(),
            hint: SharedString::default(),
            on: crew.is_all(),
            blocked: false,
            picture: None,
            switch: self.switch(Crew::everyone),
            only: None,
        };
        let flying = crew.flying();
        let name = flying.map(|l| l.name.as_str()).unwrap_or_default();
        let flown = Face {
            name: format!("Only {name}").into(),
            more: flying.and_then(|l| l.cant).unwrap_or_default().into(),
            hint: SharedString::default(),
            on: crew.is_only(name),
            blocked: flying.is_none_or(|l| l.cant.is_some()),
            picture: None,
            // Whoever is flown at the click, and a second one changes nothing.
            switch: self.switch(|crew, _| Some(crew.only_flying())),
            only: None,
        };
        let faces = crew.lines.iter().map(|line| {
            let system = line.system;
            let system = system.map(|s| eve_data::universe().systems[s].name.as_str());
            let more = [line.cant, system].into_iter().flatten();
            let hint = line.cant.is_none().then_some(ONLY);
            let (name, routes) = (line.name.clone(), self.clone());
            let only = vec![name.clone()];
            Face {
                name: name.clone().into(),
                more: more.collect::<Vec<_>>().join(" · ").into(),
                hint: hint.unwrap_or_default().into(),
                on: line.on,
                blocked: line.cant.is_some(),
                picture: line.id.and_then(|id| self.portrait(id, cx)),
                switch: self.switch(move |crew, on| Some(crew.switched(&name, on))),
                only: Some(Rc::new(move |_, cx| routes.choose(Some(only.clone()), cx))),
            }
        });
        MenuItem::faces("Characters", everyone, flown, faces.collect())
    }

    fn portrait(&self, id: u64, cx: &App) -> Option<Arc<RenderImage>> {
        let pilots = self.shared.pilots.read(cx);
        match pilots.drawn(Picture::Pilot(id), self.side) {
            Drawn::There(picture) => Some(picture),
            _ => None,
        }
    }
}

fn crew(shared: &Shared, clients: &Option<Vec<String>>, order: &Order, cx: &App) -> Crew {
    let config = shared.config(cx);
    Crew::new(
        shared.logins.read(cx).known.logins(),
        clients.as_deref(),
        order,
        config.route_characters.as_deref(),
        config.main_character.as_deref(),
        &shared.intel.read(cx).positions,
    )
    .flown(eve_focus::last().filter(|_| eve_focus::is_told()))
}

/// Their portraits, for a screen reader.
fn route_sent(who: &[&Line]) -> String {
    if who.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = who.iter().map(|l| l.name.as_str()).collect();
    format!("Route sent to {}", names.join(", "))
}

/// The only one in the game, if they aren't ticked: a button that sends at
/// once shows whose route it is. Their ID and name.
pub fn unticked(shared: &Shared, cx: &App) -> Option<(u64, String)> {
    let waypoints = shared.waypoints.read(cx);
    let order = &shared.lineup.read(cx).order;
    let crew = crew(shared, &waypoints.clients, order, cx);
    let only = crew.unticked()?;
    Some((only.id?, only.name.clone()))
}

/// Leads to where characters log in.
fn log_in(known: &Known) -> MenuItem {
    let go = |_: &mut Window, cx: &mut App| show_screen("EVE Logins", cx);
    match known {
        Known::Trouble(Problem::Locked) => MenuItem::new("Unlock on Characters", go),
        Known::Trouble(_) => MenuItem::new("Open Characters", go),
        _ => MenuItem::new("Log In on Characters", go),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn logins() -> Vec<Login> {
        vec![
            Login::made_up(1, "Ana Prime", &Use::ALL),
            Login::made_up(2, "Ben Sample", &Use::ALL),
            Login::made_up(3, "Cid Solace", &[Use::Assets]),
        ]
    }

    fn crew(clients: Option<&[&str]>, chosen: Option<&[&str]>) -> Crew {
        let (clients, chosen) = (clients.map(names), chosen.map(names));
        let main = Some("Ben Sample");
        let at = [("Ana Prime".to_string(), 7)];
        // Neither as they logged in, nor by name, nor the main first.
        let order = names(&["Dan Extra", "Cid Solace", "ben sample", "Ana Prime"]).into();
        let (clients, chosen) = (clients.as_deref(), chosen.as_deref());
        Crew::new(&logins(), clients, &order, chosen, main, &at)
    }

    #[test]
    fn says_who_can_and_why_not() {
        let crew = crew(Some(&["ana prime", "Cid Solace", "Dan Extra"]), None);
        let lines = crew.lines.iter().map(|l| (l.name.as_str(), l.cant, l.on));
        let want = [
            ("Dan Extra", Some("Not logged in"), true),
            ("Cid Solace", Some("Log in again"), true),
            ("Ana Prime", None, true),
        ];
        assert_eq!(lines.collect::<Vec<_>>(), want, "without Ben");
        assert_eq!(crew.lines[2].system, Some(7));
        assert_eq!(crew.who(), names(&["Ana Prime"]), "not who can't");
        assert_eq!(crew.cant(), None);
        // Before it's known who has one open, everyone may.
        let all = self::crew(None, None);
        assert_eq!((all.lines.len(), all.lines[1].cant), (3, None));
    }

    #[test]
    fn is_in_the_order_of_the_characters_page() {
        let of = |order: &[&str]| -> Vec<String> {
            let open = names(&["Ana Prime", "Ben Sample", "Cid Solace", "Dan Extra"]);
            let main = Some("Ben Sample");
            let order = names(order).into();
            let crew = Crew::new(&logins(), Some(&open), &order, None, main, &[]);
            assert_eq!(crew.flying().unwrap().name, "Ben Sample", "the main");
            crew.lines.into_iter().map(|l| l.name).collect()
        };
        // Neither the main first nor who has no login last.
        let page = ["Cid Solace", "Dan Extra", "Ana Prime", "Ben Sample"];
        assert_eq!(of(&page), names(&page));
        let some = of(&["Zed Gone", "cid solace"]);
        let want = names(&["Cid Solace", "Ana Prime", "Ben Sample", "Dan Extra"]);
        assert_eq!(some, want, "who isn't there is last");
    }

    #[test]
    fn says_whom_it_would_go_to_now() {
        let open: &[&str] = &["Ana Prime", "Ben Sample", "Cid Solace"];
        let says = |chosen: &[&str]| -> (Vec<String>, _) {
            let crew = crew(Some(open), Some(chosen));
            (crew.going().map(|l| l.name.clone()).collect(), crew.cant())
        };
        assert_eq!(says(&["Ana Prime"]), (names(&["Ana Prime"]), None));
        let two = says(&["Ana Prime", "Ben Sample", "Cid Solace"]);
        assert_eq!(two, (names(&["Ben Sample", "Ana Prime"]), None));
        assert_eq!(says(&[]), (names(&[]), Some("Nobody ticked")));
        let cid = says(&["Cid Solace"]);
        assert_eq!(cid, (names(&[]), Some("Nobody ticked")), "others could go");
        let nobody = crew(Some(&[]), None);
        assert_eq!(nobody.cant(), Some("No client open"));
        let two = crew(Some(&["Cid Solace", "Dan Extra"]), None);
        assert_eq!(two.cant(), Some("Nobody can now"), "for two reasons");
        // One who logged out long ago isn't sent for.
        let gone = crew(Some(open), Some(&["Ana Prime", "Zed Gone"]));
        assert_eq!(gone.who(), names(&["Ana Prime"]));
    }

    #[test]
    fn ticks_change_what_is_chosen() {
        let all = crew(None, None);
        let left = all.switched("Ana Prime", false);
        assert_eq!(left, names(&["Cid Solace", "Ben Sample"]));
        assert_eq!(all.everyone(false), Some(names(&[])));
        assert_eq!(all.everyone(true), None);
        assert!(all.is_all() && !all.is_only("Ben Sample"));
        assert_eq!(crew(None, Some(&[])).cant(), Some(NOBODY));
        assert!(!crew(None, Some(&["Ana Prime"])).is_all());
        // Who can't be ticked doesn't count.
        assert!(crew(None, Some(&["Ana Prime", "Ben Sample"])).is_all());
        // All ticked by hand isn't everyone who comes later.
        let back = crew(None, Some(&["Ben Sample", "Cid Solace"]));
        let back = back.switched("Ana Prime", true);
        let back: Vec<&str> = back.iter().map(String::as_str).collect();
        assert_eq!(back.len(), 3);
        assert!(!crew(None, Some(&back)).everyone);
    }

    #[test]
    fn the_button_is_for_who_is_flown() {
        let only = |clients, flown: Option<&str>| {
            let crew = crew(clients, None).flown(flown.map(str::to_string));
            crew.flying().unwrap().name.clone()
        };
        assert_eq!(only(None, Some("ana prime")), "Ana Prime");
        assert_eq!(
            only(None, Some("Cid Solace")),
            "Ben Sample",
            "needs a login"
        );
        assert_eq!(only(None, None), "Ben Sample", "nobody tells");
        let open: &[&str] = &["Ben Sample", "Cid Solace"];
        assert_eq!(only(Some(open), Some("Ana Prime")), "Ben Sample", "gone");
        // Neither them nor the main.
        let open: &[&str] = &["Cid Solace", "Ana Prime"];
        assert_eq!(only(Some(open), Some("Cid Solace")), "Ana Prime");
        assert_eq!(crew(None, None).only_flying(), names(&["Ben Sample"]));
        assert_eq!(crew(Some(&[]), None).only_flying(), names(&[]), "all gone");
        // Nobody can: it's said why.
        let cid = crew(Some(&["Cid Solace", "Dan Extra"]), None);
        assert!(cid.flying().unwrap().cant.is_some());
    }

    #[test]
    fn clear_route_shows_who_has_one() {
        let all = names(&["Ana Prime", "Ben Sample", "Cid Solace"]);
        let ask = Ask {
            way: Way::Set(1),
            end: None,
            who: all.clone(),
            positions: Vec::new(),
        };
        let mut routed = Routed::default();
        assert!(crew(None, None).with_route(&routed).is_empty());
        let went = all.into_iter().map(|name| (name, Ok(()))).collect();
        routed.sent(&ask, &went, &[]);
        let shown = |crew: &Crew| {
            let lines = crew.with_route(&routed);
            lines.iter().map(|l| l.name.clone()).collect::<Vec<_>>()
        };
        // In their order, and none who can't.
        let both = names(&["Ben Sample", "Ana Prime"]);
        assert_eq!(shown(&crew(None, None)), both);
        let ana = crew(None, Some(&["Ana Prime"]));
        assert_eq!(shown(&ana), names(&["Ana Prime"]), "who's ticked");
        let said = |crew: &Crew| route_sent(&crew.with_route(&routed));
        assert_eq!(
            said(&crew(None, None)),
            "Route sent to Ben Sample, Ana Prime"
        );
        assert_eq!(said(&crew(None, Some(&[]))), "");
    }

    #[test]
    fn only_one_is_ticked_and_can_be_unticked() {
        let of = |chosen: &[&str]| crew(None, Some(chosen));
        let ana = of(&["ana prime"]);
        assert!(ana.is_only("Ana Prime") && !ana.is_only("Ben Sample") && !ana.is_all());
        assert_eq!(ana.who(), names(&["Ana Prime"]));
        let both = ana.switched("Ben Sample", true);
        let both: Vec<&str> = both.iter().map(String::as_str).collect();
        assert!(!of(&both).is_only("Ana Prime"));
        let ben = of(&both).switched("Ana Prime", false);
        assert_eq!(ben, names(&["Ben Sample"]));
        // The last one ticked as well.
        assert!(of(&["Ben Sample"]).switched("Ben Sample", false).is_empty());
    }

    #[test]
    fn each_click_goes_by_those_ticked_then() {
        let open: &[&str] = &["Ana Prime", "Ben Sample", "Dan Extra"];
        let mut chosen: Option<Vec<String>> = None;
        // The menu's row was made once, for both.
        for name in ["Ana Prime", "Ben Sample"] {
            let ticked: Option<Vec<&str>> =
                (chosen.as_ref()).map(|c| c.iter().map(String::as_str).collect());
            let now = crew(Some(open), ticked.as_deref());
            chosen = Some(now.switched(name, false));
        }
        assert_eq!(chosen, Some(names(&["Dan Extra", "Cid Solace"])));
    }

    #[test]
    fn who_cannot_go_is_left_out() {
        let main = Some("Cid Solace");
        let chosen = names(&["Cid Solace", "Ana Prime"]);
        let of = |chosen| Crew::new(&logins(), None, &Order::default(), chosen, main, &[]);
        assert_eq!(of(Some(&chosen[..])).who(), names(&["Ana Prime"]));
        let all = of(None);
        assert_eq!(all.who(), names(&["Ana Prime", "Ben Sample"]));
        assert_eq!(all.flying().unwrap().name, "Ana Prime", "not the main");
    }

    #[test]
    fn who_is_not_in_the_game_keeps_their_tick() {
        let open: &[&str] = &["Ana Prime", "Cid Solace"];
        let two = crew(Some(open), Some(&["Ana Prime", "Ben Sample"]));
        assert_eq!(two.who(), names(&["Ana Prime"]));
        let cid = two.switched("Cid Solace", true);
        assert_eq!(cid, names(&["Ana Prime", "Ben Sample", "Cid Solace"]));
        // Of everyone, too.
        let all = crew(Some(open), None).switched("Ana Prime", false);
        assert_eq!(all, names(&["Cid Solace", "Ben Sample"]));
        // Only Ben is ticked, who isn't there.
        let away = crew(Some(open), Some(&["Ben Sample"]));
        assert_eq!(away.cant(), Some("Nobody ticked"));
        assert!(!away.is_all() && !away.is_only("Ana Prime"));
        // Alone in the game, she's meant.
        let ana = crew(Some(&["Ana Prime"]), Some(&["Ben Sample"]));
        assert_eq!(ana.who(), names(&["Ana Prime"]));
        assert_eq!(ana.unticked().unwrap().name, "Ana Prime");
        assert!(crew(Some(&["Ana Prime"]), None).unticked().is_none());
        assert_eq!(ana.cant(), None);
    }

    #[test]
    fn a_character_alone_is_always_meant() {
        let one = &logins()[..1];
        let not_them = names(&["Ben Sample"]);
        let open = names(&["Ana Prime", "Dan Extra"]);
        let order = Order::default();
        let crew = Crew::new(one, Some(&open), &order, Some(&not_them), None, &[]);
        assert_eq!(crew.who(), names(&["Ana Prime"]));
        assert_eq!(crew.cant(), None);
    }
}
