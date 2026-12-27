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
pub enum Who {
    /// By name.
    These(Vec<String>),
    /// Everyone who has a client open.
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub way: Way,
    pub who: Who,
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
    let names: Vec<String> = match &ask.who {
        Who::These(names) => names.clone(),
        Who::All => {
            let mut names: Vec<String> = known.logins().iter().map(|l| l.name.clone()).collect();
            let others = clients.unwrap_or_default().iter();
            names.extend(others.filter(|c| known.of(c).is_none()).cloned());
            names
        }
    };
    let one = |name: &String| {
        if clients.is_some_and(|all| !all.iter().any(|c| c.eq_ignore_ascii_case(name))) {
            return Err(Trouble::NoClient);
        }
        let login = known.of(name).ok_or(Trouble::Login(Problem::NotLoggedIn))?;
        let path = path(ask.way, || {
            let at = |p: &&(String, usize)| p.0.eq_ignore_ascii_case(name);
            let (_, system) = ask.positions.iter().find(at)?;
            Some(eve_data::universe().systems.get(*system)?.id.into())
        });
        let path = path.ok_or(Trouble::NobodyKnowsWhere)?;
        logins
            .act(login.id, Use::Waypoints, &path)
            .map_err(Trouble::Login)
    };
    let went = in_parallel(&names, one);
    Ok(names.into_iter().zip(went).collect())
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

/// How it went, in sentences.
pub fn says(ask: &Ask, went: &Went) -> Vec<(String, News)> {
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
        return vec![("No character is logged in with EVE.".into(), News::Bad)];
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
            who,
            positions: Vec::new(),
        };
        let all = ask(Who::All);
        let said = says(&all, &went);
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
        let alone = says(&all, &went[..1].to_vec());
        let words = "Destination not sent for Dan: no EVE client open.";
        assert_eq!(alone, [(words.into(), News::Bad)]);
        let one = ask(Who::These(vec!["Dan".into()]));
        assert_eq!(says(&one, &went[..1].to_vec())[0].1, News::Bad);
        assert_eq!(says(&all, &Vec::new())[0].1, News::Bad);
        let many = ["Ana", "Ben", "Cid", "Dan", "Eve", "Fay"];
        assert_eq!(listed(&many), "Ana, Ben, Cid, Dan and 2 more");
        assert_eq!(listed(&many[..5]), "Ana, Ben, Cid, Dan and Eve");
    }
}
