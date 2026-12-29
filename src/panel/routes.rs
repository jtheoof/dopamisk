//! What a menu has for the routes in the game: Set Destination, Add
//! Waypoint and Clear Route, and whose routes those change. That's one
//! choice for all of Dopamisk, kept in config.toml as names; with none it's
//! everyone who has a client open. Only a click sends anything (see
//! `crate::waypoint`).

use gpui::{App, Context, Entity, SharedString, Subscription, Window};
use gpui_component::Icon;

use super::app::show_screen;
use super::kit::{icons, ContextMenu, Groups, MenuItem};
use super::pilots::{Drawn, Known as Pilots, Viewer};
use super::screens::Shared;
use super::theme::size;
use crate::eve_data;
use crate::eve_login::{Known, Login, Problem, Use};
use crate::pilots::pictures::Picture;
use crate::waypoint::{Ask, Way, Who};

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

/// Whose routes, of those there are.
#[derive(Debug, Clone, PartialEq)]
struct Crew {
    everyone: bool,
    lines: Vec<Line>,
}

impl Crew {
    /// The main is first. `clients`: who has one open, if that's known.
    /// `chosen`: by name, or everyone.
    fn new(
        logins: &[Login],
        clients: Option<&[String]>,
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
                _ if clients.is_some_and(|all| !has(all, name)) => Some(NO_CLIENT),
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
        lines.sort_by_key(|l| Some(l.name.as_str()) != main);
        Crew {
            everyone: chosen.is_none(),
            lines,
        }
    }

    /// Those it's sent for now.
    fn going(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|l| l.on && l.cant.is_none())
    }

    fn who(&self) -> Who {
        if let [only] = &self.lines[..] {
            return Who::These(vec![only.name.clone()]);
        }
        if self.everyone {
            return Who::All;
        }
        let on = self.lines.iter().filter(|l| l.on);
        Who::These(on.map(|l| l.name.clone()).collect())
    }

    fn says(&self) -> SharedString {
        let mut going = self.going();
        match (self.everyone, going.next(), going.count()) {
            (true, ..) => "Everyone".into(),
            (_, None, _) => "Nobody".into(),
            (_, Some(one), 0) => one.name.clone().into(),
            (_, Some(_), more) => format!("{} in the Game", more + 1).into(),
        }
    }

    /// Why nothing can be sent, if nothing can.
    fn cant(&self) -> Option<&'static str> {
        // The only one there is has no tick.
        let on = |l: &&Line| l.on || self.lines.len() == 1;
        let mut why = self.lines.iter().filter(on).map(|l| l.cant);
        let first = why.next();
        match first {
            None => Some("Nobody ticked"),
            Some(None) => None,
            Some(first) if why.clone().all(|w| w == first) => first,
            _ if why.any(|w| w.is_none()) => None,
            _ => Some("Nobody can now"),
        }
    }

    fn names(&self) -> impl Iterator<Item = &String> {
        self.lines.iter().map(|l| &l.name)
    }

    /// What's chosen once one of them is ticked, or isn't any more. Without
    /// one, everyone is no more: the others are left. Ticking the last isn't
    /// everyone either, or who logs in later would be with them.
    fn switched(&self, name: &str, on: bool) -> Vec<String> {
        let ticked = self.lines.iter().filter(|l| l.on && l.name != name);
        let mut chosen: Vec<String> = ticked.map(|l| l.name.clone()).collect();
        if on {
            chosen.push(name.to_string());
        }
        chosen
    }

    /// The same of everyone: the main alone is left.
    fn everyone(&self, on: bool) -> Option<Vec<String>> {
        (!on).then(|| self.names().take(1).cloned().collect())
    }
}

/// A place a route can lead to.
#[derive(Clone)]
pub struct Goal {
    pub id: u64,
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

/// Where a menu's routes lead.
#[derive(Clone)]
pub enum To {
    /// EVE couldn't know the place.
    Nowhere,
    One(u64),
    Several {
        groups: Vec<Goals>,
        /// How many more places the map's options leave out.
        left_out: usize,
    },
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

/// The items for one menu, from when it opens.
#[derive(Clone)]
pub struct Routes {
    shared: Shared,
    /// Who had a client open then: what can be pressed goes by that, or it
    /// would change under the pointer.
    clients: Option<Vec<String>>,
    /// How many pixels a side the portraits have.
    side: u32,
}

/// Whom it's for changes as the menu is open: portraits come, and it's found
/// out who is in the game.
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
    Subscription::join(
        Subscription::join(
            cx.observe(&shared.waypoints, move |_, _, cx| on(cx, &one)),
            cx.observe(&shared.structures, move |_, _, cx| on(cx, &four)),
        ),
        Subscription::join(
            cx.observe(&shared.pilots, move |_, _: Entity<Pilots>, cx| on(cx, &two)),
            cx.observe(&shared.logins, move |_, _, cx| on(cx, &three)),
        ),
    )
}

impl Routes {
    pub fn open(shared: &Shared, window: &Window, cx: &mut App) -> Routes {
        let clients = shared.waypoints.read(cx).clients.clone();
        shared.waypoints.update(cx, |w, cx| w.look(cx));
        let side = f32::from(size::MENU_PORTRAIT) * window.scale_factor();
        let routes = Routes {
            shared: shared.clone(),
            clients,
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

    fn crew(&self, clients: Option<&[String]>, cx: &App) -> Crew {
        let config = self.shared.config(cx);
        Crew::new(
            self.shared.logins.read(cx).known.logins(),
            clients,
            config.route_characters.as_deref(),
            config.main_character.as_deref(),
            &self.shared.intel.read(cx).positions,
        )
    }

    fn choose(&self, chosen: Option<Vec<String>>, cx: &mut App) {
        (self.shared).edit(cx, move |c| c.route_characters.clone_from(&chosen));
    }

    fn item(&self, label: impl Into<SharedString>, way: Way) -> MenuItem {
        let routes = self.clone();
        MenuItem::new(label, move |_, cx| routes.send(way, cx))
    }

    /// What an item does, for a button.
    pub fn send(&self, way: Way, cx: &mut App) {
        let who = self.crew(self.clients.as_deref(), cx).who();
        let positions = self.shared.intel.read(cx).positions.to_vec();
        let ask = Ask {
            way,
            who,
            positions,
        };
        (self.shared.waypoints).update(cx, |w, cx| w.send(ask, cx));
    }

    /// `label` for where it leads: a list, or at once if there's one place.
    fn to(&self, label: &'static str, to: &To, way: fn(u64) -> Way) -> MenuItem {
        match to {
            To::Nowhere => MenuItem::new(label, |_, _| {}).disabled(true),
            To::One(id) => self.item(label, way(*id)),
            To::Several { groups, left_out } => {
                let goal = |goal: &Goal| {
                    let item = self.item(goal.name.clone(), way(goal.id));
                    let item = item.right(goal.kind.clone()).finds(goal.finds.clone());
                    let item = item.marks(goal.marks.clone()).more(goal.why.clone());
                    match &goal.icon {
                        Some(icon) => item.icon(icon.clone()),
                        None => item,
                    }
                };
                let all: usize = groups.iter().map(|g| g.goals.len()).sum();
                let long = all > LONG + 1;
                let left_out = (*left_out > 0)
                    .then(|| MenuItem::note(format!("{left_out} left out by Places in Menus")));
                let groups = groups.iter().filter(|g| !g.goals.is_empty()).map(|g| {
                    let title = long && !g.title.is_empty();
                    let title = title.then(|| MenuItem::heading(g.title));
                    title.into_iter().chain(g.goals.iter().map(goal)).collect()
                });
                let groups = groups.chain([left_out.into_iter().collect()]);
                MenuItem::submenu_of(label, groups.collect()).filtered(long)
            }
        }
    }

    /// What can be done with routes that lead there, and for whom.
    pub fn items(&self, to: &To, cx: &App) -> Vec<MenuItem> {
        let known = &self.shared.logins.read(cx).known;
        let nobody = known.logins().is_empty();
        let crew = self.crew(self.clients.as_deref(), cx);
        // What it said when it opened stays, unless there's a client since.
        let now = self.shared.waypoints.read(cx).clients.as_deref();
        let now = self.crew(now, cx).cant();
        let cant = crew.cant().and(now).filter(|_| !nobody);
        // Alone in its process, a window has no settings to log in on.
        let alone = self.shared.status.read(cx).one_window;
        let cant = cant.or((nobody && alone).then_some(match known {
            Known::Read(_) => "Not logged in",
            _ => "No logins read",
        }));
        let ready = |item: MenuItem| item.disabled(nobody && !alone).blocked(cant);
        let set = self.to("Set Destination", to, Way::Set);
        let mut items = vec![
            ready(set).icon(icons::DESTINATION),
            ready(self.to("Add Waypoint", to, Way::Add)),
            ready(self.item("Clear Route", Way::Clear)),
        ];
        if nobody {
            if !alone {
                items.push(log_in(known));
            }
        } else if crew.lines.len() > 1 {
            let who = MenuItem::submenu_of("Characters", self.characters(known, cx));
            let who = who.icon(icons::CHARACTERS).right(crew.says());
            items.push(who.room_for("12 in the Game"));
        }
        items
    }

    fn characters(&self, known: &Known, cx: &App) -> Groups {
        // The same lines as when it opened: only whether they can is newer.
        let then = self.crew(self.clients.as_deref(), cx);
        let now = self.shared.waypoints.read(cx).clients.as_deref();
        let now = self.crew(now, cx);
        let routes = self.clone();
        let of_all = then.clone();
        let everyone = MenuItem::check("Everyone in the Game", then.everyone, move |on, _, cx| {
            routes.choose(of_all.everyone(on), cx);
        });
        let lines = then.lines.iter().map(|line| {
            let cant = match now.lines.iter().find(|l| l.name == line.name) {
                Some(now) => now.cant,
                None => line.cant,
            };
            let system = line.system;
            let system = system.map(|s| eve_data::universe().systems[s].name.clone());
            let (switch, only) = (self.clone(), self.clone());
            let (crew, name) = (then.clone(), line.name.clone());
            let alone = line.name.clone();
            let item = MenuItem::check(line.name.clone(), line.on, move |on, _, cx| {
                switch.choose(Some(crew.switched(&name, on)), cx);
            });
            item.portrait(line.id.and_then(|id| self.portrait(id, cx)))
                .right(system.unwrap_or_default())
                .only(move |_, cx| only.choose(Some(vec![alone.clone()]), cx))
                .room_for(NO_CLIENT)
                .blocked(cant)
        });
        let alone = self.shared.status.read(cx).one_window;
        let log_in = (!alone).then(|| log_in(known));
        vec![
            vec![everyone],
            lines.collect(),
            log_in.into_iter().collect(),
        ]
    }

    fn portrait(&self, id: u64, cx: &App) -> Option<std::sync::Arc<gpui::RenderImage>> {
        let pilots = self.shared.pilots.read(cx);
        match pilots.drawn(Picture::Pilot(id), self.side) {
            Drawn::There(picture) => Some(picture),
            _ => None,
        }
    }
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
        Crew::new(&logins(), clients.as_deref(), chosen.as_deref(), main, &at)
    }

    #[test]
    fn says_who_can_and_why_not() {
        let crew = crew(Some(&["ana prime", "Dan Extra"]), None);
        let lines = crew.lines.iter().map(|l| (l.name.as_str(), l.cant, l.on));
        let want = [
            ("Ben Sample", Some("No client open"), true),
            ("Ana Prime", None, true),
            ("Cid Solace", Some("Log in again"), true),
            ("Dan Extra", Some("Not logged in"), true),
        ];
        assert_eq!(lines.collect::<Vec<_>>(), want, "the main first");
        assert_eq!(crew.lines[1].system, Some(7));
        assert_eq!((crew.who(), crew.says()), (Who::All, "Everyone".into()));
        assert_eq!(crew.cant(), None);
        // Before it's known who has one open, everyone may.
        assert_eq!(self::crew(None, None).lines[0].cant, None);
    }

    #[test]
    fn says_whom_it_would_go_to_now() {
        let open: &[&str] = &["Ana Prime", "Ben Sample"];
        let says = |chosen: &[&str]| {
            let crew = crew(Some(open), Some(chosen));
            (crew.says().to_string(), crew.cant())
        };
        assert_eq!(says(&["Ana Prime"]), ("Ana Prime".into(), None));
        let two = says(&["Ana Prime", "Ben Sample", "Cid Solace"]);
        assert_eq!(two, ("2 in the Game".into(), None));
        assert_eq!(says(&[]), ("Nobody".into(), Some("Nobody ticked")));
        let cid = says(&["Cid Solace"]);
        assert_eq!(cid, ("Nobody".into(), Some("Log in again")));
        let nobody = crew(Some(&[]), None);
        assert_eq!(nobody.cant(), Some("Nobody can now"), "for two reasons");
        // One who logged out long ago isn't sent for.
        let gone = crew(Some(open), Some(&["Ana Prime", "Zed Gone"]));
        assert_eq!(gone.who(), Who::These(names(&["Ana Prime"])));
    }

    #[test]
    fn ticks_change_what_is_chosen() {
        let all = crew(None, None);
        let left = all.switched("Ana Prime", false);
        assert_eq!(left, names(&["Ben Sample", "Cid Solace"]));
        assert_eq!(all.everyone(false), Some(names(&["Ben Sample"])));
        assert_eq!(all.everyone(true), None);
        // All ticked by hand isn't everyone.
        let back = crew(None, Some(&["Ben Sample", "Cid Solace"]));
        let back = back.switched("Ana Prime", true);
        let back: Vec<&str> = back.iter().map(String::as_str).collect();
        assert_eq!(back.len(), 3);
        assert!(!crew(None, Some(&back)).everyone);
    }

    #[test]
    fn a_character_alone_is_always_meant() {
        let one = &logins()[..1];
        let not_them = names(&["Ben Sample"]);
        let open = names(&["Ana Prime", "Dan Extra"]);
        let crew = Crew::new(one, Some(&open), Some(&not_them), None, &[]);
        assert_eq!(crew.who(), Who::These(names(&["Ana Prime"])));
        assert_eq!(crew.cant(), None);
    }
}
