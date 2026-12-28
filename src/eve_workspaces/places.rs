//! Which workspaces count as EVE's: those with a client, those one was minimized
//! from, and for a while those where the last one closed.

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::Eve;

/// How long a workspace still counts once a client there has closed: it may be
/// starting again.
const LINGER: Duration = Duration::from_secs(30);

/// Where Hyprland has the windows Dopamisk minimizes: its special workspace
/// without a name of its own.
const HYPR_MINIMIZED: [&str; 2] = ["special", "special:special"];
/// Sway's output for them, its scratchpad.
const SWAY_MINIMIZED: &str = "__i3";

/// An EVE client's window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    /// The desktop's name for the window.
    id: String,
    workspace: String,
    /// The monitor that workspace is on.
    screen: String,
    minimized: bool,
}

/// What the desktop shows, and where the clients are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desktop {
    /// A monitor and a workspace shown on it. Two for one with Hyprland's
    /// special workspace over the other.
    shown: Vec<(String, String)>,
    clients: Vec<Client>,
}

impl Desktop {
    /// From Hyprland's `monitors` and `clients`.
    pub fn of_hyprland(
        monitors: &[Value],
        windows: &[Value],
        is_client: impl Fn(&Value) -> bool,
    ) -> Self {
        let named = |v: &Value| v.as_str().filter(|n| !n.is_empty()).map(str::to_string);
        let shown = monitors.iter().flat_map(|m| {
            ["activeWorkspace", "specialWorkspace"]
                .into_iter()
                .filter_map(move |which| Some((named(&m["name"])?, named(&m[which]["name"])?)))
        });
        let clients = windows.iter().filter(|w| is_client(w)).filter_map(|w| {
            let workspace = named(&w["workspace"]["name"])?;
            let on = w["monitor"].as_i64()?;
            let monitor = monitors.iter().find(|m| m["id"].as_i64() == Some(on));
            Some(Client {
                screen: monitor.and_then(|m| named(&m["name"])).unwrap_or_default(),
                id: named(&w["address"])?,
                minimized: HYPR_MINIMIZED.contains(&workspace.as_str()),
                workspace,
            })
        });
        Desktop {
            shown: shown.collect(),
            clients: clients.collect(),
        }
    }

    /// From Sway's tree.
    pub fn of_sway(tree: &Value, is_client: impl Fn(&Value) -> bool) -> Self {
        let mut desktop = Desktop::default();
        for output in tree["nodes"].as_array().into_iter().flatten() {
            let Some(name) = output["name"].as_str() else {
                continue;
            };
            let minimized = name == SWAY_MINIMIZED;
            if let (false, Some(shown)) = (minimized, output["current_workspace"].as_str()) {
                desktop.shown.push((name.into(), shown.into()));
            }
            for workspace in output["nodes"].as_array().into_iter().flatten() {
                let Some(on) = workspace["name"].as_str() else {
                    continue;
                };
                let mut add = |window: &Value| {
                    if let (true, Some(id)) = (is_client(window), window["id"].as_u64()) {
                        desktop.clients.push(Client {
                            id: id.to_string(),
                            workspace: on.into(),
                            screen: name.into(),
                            minimized,
                        });
                    }
                };
                each_inside(workspace, &mut add);
            }
        }
        desktop
    }
}

/// Every container in one of Sway's.
fn each_inside(node: &Value, visit: &mut dyn FnMut(&Value)) {
    for key in ["nodes", "floating_nodes"] {
        for child in node[key].as_array().into_iter().flatten() {
            visit(child);
            each_inside(child, visit);
        }
    }
}

/// A workspace, and the monitor it was last seen on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    workspace: String,
    screen: String,
}

impl Place {
    /// It may be on another monitor by now.
    fn follow(&mut self, shown: &[(String, String)]) {
        if let Some((screen, _)) = shown.iter().find(|(_, w)| *w == self.workspace) {
            self.screen.clone_from(screen);
        }
    }
}

/// Remembers what the desktop doesn't say: where a minimized client was, and
/// where one was that closed.
#[derive(Default)]
pub struct Places {
    /// By window, the last workspace it was on and not minimized.
    homes: HashMap<String, Place>,
    /// Workspaces where a client closed, and until when they count.
    closed: Vec<(Place, Instant)>,
}

impl Places {
    pub fn look(&mut self, desktop: &Desktop, now: Instant) -> Eve {
        let clients = &desktop.clients;
        for client in clients.iter().filter(|c| !c.minimized) {
            let place = Place {
                workspace: client.workspace.clone(),
                screen: client.screen.clone(),
            };
            self.homes.insert(client.id.clone(), place);
        }
        let closed = &mut self.closed;
        self.homes.retain(|id, home| {
            let there = clients.iter().any(|c| c.id == *id);
            if !there {
                closed.push((home.clone(), now + LINGER));
            }
            there
        });
        closed.retain(|(_, until)| *until > now);

        if self.homes.is_empty() && self.closed.is_empty() && !clients.is_empty() {
            // All were minimized before Dopamisk saw them.
            return Eve::Unknown;
        }
        let closed = self.closed.iter_mut().map(|(place, _)| place);
        let places: Vec<&Place> = (self.homes.values_mut().chain(closed))
            .map(|place| {
                place.follow(&desktop.shown);
                &*place
            })
            .collect();
        // A minimized one also counts where it is, while that's shown.
        let has_eve = |workspace: &String| {
            clients.iter().any(|c| c.workspace == *workspace)
                || places.iter().any(|p| p.workspace == *workspace)
        };
        let on = desktop.shown.iter().filter(|(_, w)| has_eve(w));
        let shown: BTreeSet<_> = on.map(|(screen, _)| screen.clone()).collect();
        let any = places.iter().map(|p| p.screen.clone());
        Eve::On {
            any: any.chain(shown.iter().cloned()).collect(),
            shown,
        }
    }

    /// When to look again though nothing happens.
    pub fn next(&self) -> Option<Instant> {
        self.closed.iter().map(|(_, until)| *until).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn eve(window: &Value) -> bool {
        window["eve"].as_bool() == Some(true)
    }

    fn client(id: &str, workspace: &str) -> Client {
        Client {
            id: id.into(),
            workspace: workspace.into(),
            screen: "DP-1".into(),
            minimized: HYPR_MINIMIZED.contains(&workspace),
        }
    }

    fn desktop(shown: &[(&str, &str)], clients: &[Client]) -> Desktop {
        Desktop {
            shown: (shown.iter().map(|(s, w)| (s.to_string(), w.to_string()))).collect(),
            clients: clients.to_vec(),
        }
    }

    /// Clients on "DP-1", and the monitors that show one.
    fn on(shown: &[&str]) -> Eve {
        let shown: BTreeSet<_> = shown.iter().map(|s| s.to_string()).collect();
        let mut any = shown.clone();
        any.insert("DP-1".into());
        Eve::On { shown, any }
    }

    fn nowhere() -> Eve {
        Eve::On {
            shown: BTreeSet::new(),
            any: BTreeSet::new(),
        }
    }

    #[test]
    fn follows_the_workspace_shown_on_each_monitor() {
        let mut places = Places::default();
        let now = Instant::now();
        let clients = [client("a", "2"), client("b", "4")];
        let mut look = |shown: &[(&str, &str)]| places.look(&desktop(shown, &clients), now);
        assert_eq!(look(&[("DP-1", "2"), ("DP-2", "3")]), on(&["DP-1"]));
        assert_eq!(look(&[("DP-1", "1"), ("DP-2", "4")]), on(&["DP-2"]));
        assert_eq!(look(&[("DP-1", "1"), ("DP-2", "3")]), on(&[]));
    }

    #[test]
    fn a_client_is_on_one_monitor() {
        let mut places = Places::default();
        let now = Instant::now();
        let there = Client {
            screen: "DP-2".into(),
            ..client("a", "4")
        };
        let only = |shown: &[&str]| Eve::On {
            shown: shown.iter().map(|s| s.to_string()).collect(),
            any: BTreeSet::from(["DP-2".to_string()]),
        };
        let shown = [("DP-1", "1"), ("DP-2", "3")];
        let hidden = desktop(&shown, std::slice::from_ref(&there));
        assert_eq!(places.look(&hidden, now), only(&[]));
        // Still so once it has closed.
        let shown = [("DP-1", "1"), ("DP-2", "4")];
        assert_eq!(places.look(&desktop(&shown, &[]), now), only(&["DP-2"]));
        // Its workspace went to the other one.
        assert_eq!(
            places.look(&desktop(&[("DP-1", "4")], &[]), now),
            on(&["DP-1"])
        );
    }

    #[test]
    fn a_client_moved_counts_where_it_went() {
        let mut places = Places::default();
        let now = Instant::now();
        let shown = [("DP-1", "2")];
        assert_eq!(
            places.look(&desktop(&shown, &[client("a", "2")]), now),
            on(&["DP-1"])
        );
        assert_eq!(
            places.look(&desktop(&shown, &[client("a", "5")]), now),
            on(&[])
        );
        assert_eq!(places.next(), None);
    }

    #[test]
    fn a_minimized_client_counts_where_it_was() {
        let mut places = Places::default();
        let now = Instant::now();
        let shown = [("DP-1", "2")];
        places.look(&desktop(&shown, &[client("a", "2")]), now);
        let minimized = [client("a", "special:special")];
        assert_eq!(
            places.look(&desktop(&shown, &minimized), now),
            on(&["DP-1"])
        );
        assert_eq!(
            places.look(&desktop(&[("DP-1", "1")], &minimized), now),
            on(&[])
        );
        // And where it is, while that's shown.
        let over = [("DP-1", "1"), ("DP-1", "special:special")];
        assert_eq!(places.look(&desktop(&over, &minimized), now), on(&["DP-1"]));
    }

    #[test]
    fn there_is_no_telling_where_one_already_minimized_was() {
        let mut places = Places::default();
        let now = Instant::now();
        let shown = [("DP-1", "2")];
        let minimized = client("a", "special:special");
        let alone = desktop(&shown, std::slice::from_ref(&minimized));
        assert_eq!(places.look(&alone, now), Eve::Unknown);
        // Another says where EVE is.
        let two = desktop(&shown, &[minimized, client("b", "3")]);
        assert_eq!(places.look(&two, now), on(&[]));
    }

    #[test]
    fn a_workspace_counts_for_a_while_after_a_client_closed() {
        let mut places = Places::default();
        let start = Instant::now();
        let shown = [("DP-1", "2")];
        places.look(&desktop(&shown, &[client("a", "2")]), start);
        assert_eq!(places.look(&desktop(&shown, &[]), start), on(&["DP-1"]));
        assert_eq!(places.next(), Some(start + LINGER));
        // Not on another workspace meanwhile.
        assert_eq!(places.look(&desktop(&[("DP-1", "1")], &[]), start), on(&[]));
        let later = start + LINGER;
        assert_eq!(places.look(&desktop(&shown, &[]), later), nowhere());
        assert_eq!(places.next(), None);
    }

    #[test]
    fn reads_hyprland() {
        let monitors = [
            json!({"id": 0, "name": "DP-1", "activeWorkspace": {"id": 2, "name": "2"},
                   "specialWorkspace": {"id": 0, "name": ""}}),
            json!({"id": 1, "name": "DP-2", "activeWorkspace": {"id": 3, "name": "web"},
                   "specialWorkspace": {"id": -98, "name": "special:notes"}}),
        ];
        let window = |id: &str, eve: bool, workspace: &str| json!({"address": id, "eve": eve, "monitor": 0, "workspace": {"name": workspace}});
        let windows = [
            window("0x1", true, "2"),
            window("0x2", false, "web"),
            window("0x3", true, "special:special"),
            // Not on any yet.
            window("0x4", true, ""),
        ];
        let found = Desktop::of_hyprland(&monitors, &windows, eve);
        let shown = [("DP-1", "2"), ("DP-2", "web"), ("DP-2", "special:notes")];
        let clients = [client("0x1", "2"), client("0x3", "special:special")];
        assert_eq!(found, desktop(&shown, &clients));
        assert!(!found.clients[0].minimized && found.clients[1].minimized);
    }

    #[test]
    fn reads_sway() {
        let window = |id: u32, eve: bool| json!({"id": id, "type": "con", "eve": eve});
        let space = |name: &str, tiled: Value, floating: Value| json!({"name": name, "type": "workspace", "nodes": tiled, "floating_nodes": floating});
        let tree = json!({"nodes": [
            {"name": "__i3", "nodes": [space("__i3_scratch", json!([]), json!([window(9, true)]))]},
            {"name": "DP-1", "current_workspace": "2", "nodes": [
                space("1", json!([window(5, false)]), json!([])),
                // In a split.
                space("2", json!([{"id": 6, "nodes": [window(7, true)]}]), json!([])),
            ]},
        ]});
        let found = Desktop::of_sway(&tree, eve);
        let minimized = Client {
            minimized: true,
            screen: "__i3".into(),
            ..client("9", "__i3_scratch")
        };
        assert_eq!(
            found,
            desktop(&[("DP-1", "2")], &[minimized, client("7", "2")])
        );
    }
}
