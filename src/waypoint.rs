//! Setting a destination in the game, for some characters or all of them:
//! the only thing that Dopamisk changes there. Only ever because of a
//! click: nothing here, or that calls it, may do it by itself.
//!
//! EVE only says that it heard, be the character in the game or not. So
//! who has a client open is looked at here first.
//!
//! It waits for the network: call it from a worker thread.

use crate::eve_api::in_parallel;
use crate::eve_data;
use crate::eve_login::{Known, Logins, Problem, Use};
use crate::eve_match::running_client_pids;
use crate::intel::positions::Clients;
use crate::window_manager::WindowManager;
use std::sync::{Arc, OnceLock};

/// What to do with a character's route. A destination is the ID of a
/// station, a structure or a system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Go there, and nowhere else.
    Set(u64),
    /// Go there, too, after the rest.
    Add(u64),
    /// Go nowhere.
    Clear,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub way: Way,
    /// The index of the system it leads to, if that's known.
    pub end: Option<usize>,
    /// Whose routes, by name.
    pub who: Vec<String>,
    /// Where the characters are: their name, and the index of the system.
    pub positions: Vec<(String, usize)>,
}

/// Why it wasn't done for a character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NoClient,
    /// Clearing a route is going where one is.
    NobodyKnowsWhere,
    Login(Problem),
}

/// How it went, by character.
pub type Went = Vec<(String, Result<(), Trouble>)>;

/// Who has a route that Dopamisk sent, by name, and the index of the system it
/// ends in, if that's known. Only as far as it can tell: EVE doesn't say what's
/// changed in the game. Never kept, nor in a log.
#[derive(Default)]
pub struct Routed(Vec<(String, Option<usize>)>);

impl Routed {
    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
    }

    /// EVE answered for each. `positions`: where they are by now.
    pub fn sent(&mut self, ask: &Ask, went: &Went, positions: &[(String, usize)]) {
        for (name, _) in went.iter().filter(|(_, how)| how.is_ok()) {
            let is_there = ask.end.is_some() && at(positions, name) == ask.end;
            // A waypoint where they are leaves the rest of their route.
            if matches!(ask.way, Way::Add(_)) && is_there {
                continue;
            }
            self.0.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
            if ask.way != Way::Clear && !is_there {
                self.0.push((name.clone(), ask.end));
            }
        }
    }

    /// Whoever is where their route ends has none any more. Whether that's
    /// somebody.
    pub fn arrived(&mut self, positions: &[(String, usize)]) -> bool {
        let before = self.0.len();
        (self.0).retain(|(name, end)| end.is_none() || at(positions, name) != *end);
        self.0.len() != before
    }
}

/// The index of the system they're in, if that's known.
fn at(positions: &[(String, usize)], name: &str) -> Option<usize> {
    let there = positions.iter().find(|p| p.0.eq_ignore_ascii_case(name));
    there.map(|(_, system)| *system)
}

/// The characters with a client open on this computer, or None if there's no
/// telling on this desktop.
pub fn open_clients() -> Option<Vec<String>> {
    clients()
        .map_err(|e| eprintln!("Couldn't tell which EVE clients are open: {e:#}"))
        .ok()
}

/// The same, for who asks again and again: why not isn't in the log.
pub fn clients() -> anyhow::Result<Vec<String>> {
    let clients = windows()?.get_eve_windows()?;
    Ok(clients.into_iter().map(|w| w.title).collect())
}

/// The same, with whether there may be more than those, see [`Clients::seen`].
pub fn seen_clients() -> Option<Clients> {
    let running = || running_client_pids().len();
    Some(Clients::seen(clients().ok()?, sees_all(), running))
}

/// Whether [`clients`] lists the windows of Wayland too, where there are any.
#[cfg(unix)]
fn sees_all() -> bool {
    use crate::window_manager::{
        detect_display_server, detect_wayland_compositor, DisplayServer, WaylandCompositor,
    };
    detect_display_server() == DisplayServer::X11
        || matches!(
            detect_wayland_compositor(),
            WaylandCompositor::Hyprland | WaylandCompositor::Sway
        )
}

#[cfg(not(unix))]
fn sees_all() -> bool {
    true
}

fn windows() -> anyhow::Result<&'static Arc<dyn WindowManager>> {
    static WINDOWS: OnceLock<Arc<dyn WindowManager>> = OnceLock::new();
    match WINDOWS.get() {
        Some(windows) => Ok(windows),
        None => {
            let made = crate::create_window_manager()?;
            Ok(WINDOWS.get_or_init(|| made))
        }
    }
}

/// Bring a character's client to the front, as a click on their preview does.
pub fn focus_client(character: &str) -> anyhow::Result<()> {
    let windows = windows()?;
    let clients = windows.get_eve_windows()?;
    let client = clients.iter().find(|w| w.title == character);
    let client = client.ok_or_else(|| anyhow::anyhow!("none is open for that character"))?;
    windows.activate_window(client.id)
}

/// Do it, for each of those asked for. `clients`: see [`open_clients`].
/// Without knowing them, EVE is asked for everyone.
pub fn send(logins: &Logins, ask: &Ask, clients: Option<&[String]>) -> Result<Went, Problem> {
    let known = match logins.known() {
        known @ Known::Read(_) => known,
        _ => logins.look(),
    };
    let known = match known {
        // They've just asked for something that needs it.
        Known::Trouble(Problem::Locked) => logins.unlock(),
        known => known,
    };
    if let Known::Trouble(problem) = known {
        return Err(problem);
    }
    let in_game =
        |name: &String| clients.is_none_or(|all| all.iter().any(|c| c.eq_ignore_ascii_case(name)));
    let one = |name: &String| {
        if !in_game(name) {
            return Err(Trouble::NoClient);
        }
        let login = known.of(name).ok_or(Trouble::Login(Problem::NotLoggedIn))?;
        let path = path(ask.way, || {
            let system = at(&ask.positions, name)?;
            Some(eve_data::universe().systems.get(system)?.id.into())
        });
        let path = path.ok_or(Trouble::NobodyKnowsWhere)?;
        logins
            .act(login.id, Use::Waypoints, &path)
            .map_err(Trouble::Login)
    };
    let went = in_parallel(&ask.who, one);
    Ok(ask.who.iter().cloned().zip(went).collect())
}

/// What to ask EVE. `here`: the system the character is in.
fn path(way: Way, here: impl Fn() -> Option<u64>) -> Option<String> {
    let (to, clear) = match way {
        Way::Set(to) => (to, true),
        Way::Add(to) => (to, false),
        Way::Clear => (here()?, true),
    };
    Some(format!(
        "ui/autopilot/waypoint?destination_id={to}&clear_other_waypoints={clear}\
         &add_to_beginning=false"
    ))
}

/// How a sentence about it is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    Good,
    /// Only to know: some of them aren't in the game.
    Aside,
    Bad,
}

/// How it went, in sentences. `logged_in`: whether anybody is.
pub fn says(ask: &Ask, went: &Went, logged_in: bool) -> Vec<(String, News)> {
    // It's no more than sent: EVE only says that it heard.
    let (sent, not_sent) = match ask.way {
        Way::Set(_) => ("Destination sent to EVE for", "Destination not sent for"),
        Way::Add(_) => ("Waypoint sent to EVE for", "Waypoint not sent for"),
        Way::Clear => (
            "Clearing the route sent to EVE for",
            "Route not cleared for",
        ),
    };
    if went.is_empty() {
        let why = match logged_in {
            // With one open there would be somebody to send it for.
            true => "No EVE client is open.",
            false => "No character is logged in with EVE.",
        };
        return vec![(why.into(), News::Bad)];
    }
    let mut said: Vec<(&Result<(), Trouble>, Vec<&str>)> = Vec::new();
    for (name, how) in went {
        match said.iter_mut().find(|(h, _)| *h == how) {
            Some((_, names)) => names.push(name),
            None => said.push((how, vec![name])),
        }
    }
    let some_did = went.iter().any(|(_, how)| how.is_ok());
    // The good news first.
    said.sort_by_key(|(how, _)| how.is_err());
    let sentence = |(how, names): (&Result<(), Trouble>, Vec<&str>)| {
        let names = listed(&names);
        match how {
            Ok(()) => (format!("{sent} {names}."), News::Good),
            Err(trouble) => {
                let aside = some_did && *trouble == Trouble::NoClient;
                let news = if aside { News::Aside } else { News::Bad };
                // After good news, what it's about is clear.
                let not = if some_did { "Not for" } else { not_sent };
                (format!("{not} {names}: {}", why(trouble)), news)
            }
        }
    };
    said.into_iter().map(sentence).collect()
}

fn why(trouble: &Trouble) -> String {
    match trouble {
        Trouble::NoClient => "no EVE client open.".into(),
        Trouble::NobodyKnowsWhere => "EVE's chat logs don't say where they are.".into(),
        Trouble::Login(Problem::NotLoggedIn) => "not logged in with EVE in Dopamisk.".into(),
        Trouble::Login(Problem::Lacks(_)) => "log in with EVE again to allow it.".into(),
        Trouble::Login(problem) => problem.to_string(),
    }
}

/// "Ana, Ben and Cid", and at most so many.
pub fn listed(names: &[&str]) -> String {
    const MOST: usize = 5;
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [some @ .., last] if names.len() <= MOST => format!("{} and {last}", some.join(", ")),
        _ => {
            let some = names[..MOST - 1].join(", ");
            format!("{some} and {} more", names.len() - (MOST - 1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_eve_for_what_was_clicked() {
        let here = || Some(30000142);
        let all = "&add_to_beginning=false";
        assert_eq!(
            path(Way::Set(60003760), here).unwrap(),
            format!(
                "ui/autopilot/waypoint?destination_id=60003760&clear_other_waypoints=true{all}"
            )
        );
        assert_eq!(
            path(Way::Add(1_035_466_617_946), here).unwrap(),
            format!(
                "ui/autopilot/waypoint?destination_id=1035466617946\
                 &clear_other_waypoints=false{all}"
            )
        );
        assert_eq!(
            path(Way::Clear, here).unwrap(),
            format!(
                "ui/autopilot/waypoint?destination_id=30000142&clear_other_waypoints=true{all}"
            )
        );
        assert_eq!(path(Way::Clear, || None), None);
    }

    #[test]
    fn remembers_who_was_sent_a_route() {
        let send = |routed: &mut Routed, way, end, went: &[(&str, bool)], positions: &[_]| {
            let went = went.iter().map(|&(name, ok)| {
                let how = if ok { Ok(()) } else { Err(Trouble::NoClient) };
                (name.to_string(), how)
            });
            let went: Went = went.collect();
            let ask = Ask {
                way,
                end,
                who: went.iter().map(|w| w.0.clone()).collect(),
                positions: Vec::new(),
            };
            routed.sent(&ask, &went, positions);
        };
        let who = |routed: &Routed| ["Ana", "Ben"].map(|name| routed.has(name));
        let at = |ana, ben| vec![("ana".to_string(), ana), ("Ben".to_string(), ben)];
        let (set, add) = (Way::Set(1), Way::Add(1));
        let mut routed = Routed::default();
        // EVE heard it for one of them only.
        let one = [("Ana", true), ("Ben", false)];
        send(&mut routed, set, Some(7), &one, &at(1, 2));
        assert_eq!(who(&routed), [true, false]);
        send(&mut routed, add, Some(8), &[("Ben", true)], &at(1, 2));
        assert_eq!(who(&routed), [true, true]);
        send(&mut routed, Way::Clear, None, &one, &at(1, 2));
        assert_eq!(who(&routed), [false, true], "Ben's wasn't cleared");
        // On the way, and there.
        assert!(!routed.arrived(&at(8, 7)));
        assert!(routed.arrived(&at(8, 8)));
        assert_eq!(who(&routed), [false, false]);
        // Where they are already: nowhere to go.
        let both = [("Ana", true), ("Ben", true)];
        send(&mut routed, set, Some(7), &both, &at(7, 2));
        assert_eq!(who(&routed), [false, true]);
        // Such a waypoint doesn't end the route they have, a destination does.
        send(&mut routed, add, Some(2), &both, &at(2, 2));
        assert_eq!(who(&routed), [false, true]);
        send(&mut routed, set, Some(2), &both, &at(2, 2));
        assert_eq!(who(&routed), [false, false]);
        // The last one counts.
        send(&mut routed, set, Some(7), &both, &at(1, 1));
        send(&mut routed, add, Some(8), &both, &at(1, 1));
        assert!(!routed.arrived(&at(7, 7)));
        assert!(routed.arrived(&at(8, 7)));
        // Somewhere unknown: nobody can tell that they're there.
        send(&mut routed, set, None, &both, &at(1, 1));
        assert!(!routed.arrived(&at(8, 8)) && !routed.arrived(&[]));
        assert_eq!(who(&routed), [true, true]);
    }

    #[test]
    fn says_how_it_went_for_each() {
        let name = |n: &str| n.to_string();
        let went = vec![
            (name("Dan"), Err(Trouble::NoClient)),
            (name("Ana"), Ok(())),
            (
                name("Eve"),
                Err(Trouble::Login(Problem::Lacks(Use::Waypoints))),
            ),
            (name("Ben"), Ok(())),
            (name("Cid"), Err(Trouble::NoClient)),
        ];
        let ask = |who| Ask {
            way: Way::Set(1),
            end: None,
            who,
            positions: Vec::new(),
        };
        let all = ask(Vec::new());
        let said = says(&all, &went, true);
        let said: Vec<(&str, News)> = said.iter().map(|(s, n)| (s.as_str(), *n)).collect();
        assert_eq!(
            said,
            [
                ("Destination sent to EVE for Ana and Ben.", News::Good),
                ("Not for Dan and Cid: no EVE client open.", News::Aside),
                ("Not for Eve: log in with EVE again to allow it.", News::Bad),
            ]
        );
        // It's bad news when it's all there is, or of the one asked for.
        let alone = says(&all, &went[..1].to_vec(), true);
        let words = "Destination not sent for Dan: no EVE client open.";
        assert_eq!(alone, [(words.into(), News::Bad)]);
        let one = ask(vec!["Dan".into()]);
        assert_eq!(says(&one, &went[..1].to_vec(), true)[0].1, News::Bad);
        let nobody = |logged_in| says(&all, &Vec::new(), logged_in).remove(0);
        let bad = |says: &str| (says.to_string(), News::Bad);
        assert_eq!(nobody(true), bad("No EVE client is open."));
        assert_eq!(nobody(false), bad("No character is logged in with EVE."));
        let many = ["Ana", "Ben", "Cid", "Dan", "Eve", "Fay"];
        assert_eq!(listed(&many), "Ana, Ben, Cid, Dan and 2 more");
        assert_eq!(listed(&many[..5]), "Ana, Ben, Cid, Dan and Eve");
    }
}
