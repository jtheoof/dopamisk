//! Which monitor the EVE client used last is on, by its connector's name
//! ("DP-1"), as far as each desktop says. It's only asked when something is
//! about to show there, and while the settings draw that monitor: nothing is
//! watched in between.
//!
//! - **Hyprland** keeps the order its windows were focused in: the answer
//!   is exact.
//! - **Sway** keeps that order inside each output, and that of the outputs:
//!   the output focused last that shows a client, or else that has one.
//! - **KDE Plasma** says nothing to other programs, but EVE is an X11
//!   window there, and XWayland knows the active one, which is over which,
//!   and where: the active client, or else the topmost.
//! - **GNOME and X11** can't show our windows over the game: not asked.

use crate::eve_match::pid_is_eve_client;
use crate::wayland_backends::{run_hyprctl, SwayManager};
use crate::window_manager::{
    detect_display_server, detect_wayland_compositor, DisplayServer, WaylandCompositor,
};
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use x11rb::connection::Connection as _;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

/// How much of a monitor's edges bars and docks keep for themselves, in
/// logical pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Taken {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// What the desktop says of its monitors.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Desk {
    /// The one EVE is on, as [`last_used`] has it.
    pub eves: Option<String>,
    /// By the monitor's name, where the desktop tells: KDE Plasma doesn't.
    pub taken: HashMap<String, Taken>,
    /// It doesn't tell what's taken.
    pub is_silent: bool,
}

/// The last try to ask failed: said once, as it's asked again and again.
static FAILED: AtomicBool = AtomicBool::new(false);

/// All of it, asked once. Not for the UI thread either.
pub fn desk() -> Desk {
    if detect_display_server() != DisplayServer::Wayland {
        return Desk::default();
    }
    let found = match detect_wayland_compositor() {
        WaylandCompositor::Hyprland => ask_hyprctl("monitors").and_then(|monitors| {
            Ok(Desk {
                eves: on_hyprland(&ask_hyprctl("clients")?, &monitors, is_client),
                taken: taken_on_hyprland(&monitors),
                is_silent: false,
            })
        }),
        WaylandCompositor::Sway => SwayManager::new().and_then(|sway| {
            let tree = sway.get_tree()?;
            Ok(Desk {
                eves: on_sway(&tree, is_client),
                taken: taken_on_sway(&tree),
                is_silent: false,
            })
        }),
        _ => Ok(Desk {
            eves: last_used(),
            is_silent: true,
            ..Desk::default()
        }),
    };
    let failed_before = FAILED.swap(found.is_err(), Ordering::Relaxed);
    found.unwrap_or_else(|e| {
        if !failed_before {
            eprintln!("Couldn't ask about the monitors: {e:#}");
        }
        Desk::default()
    })
}

/// The monitor's name. `None` without a client, or where there's no
/// telling. Not for the UI thread: it waits for the compositor.
pub fn last_used() -> Option<String> {
    if detect_display_server() != DisplayServer::Wayland {
        return None;
    }
    let found = match detect_wayland_compositor() {
        WaylandCompositor::Hyprland => ask_hyprland(),
        WaylandCompositor::Sway => ask_sway(),
        WaylandCompositor::Kde => ask_xwayland(),
        WaylandCompositor::Gnome | WaylandCompositor::Other => Ok(None),
    };
    found.unwrap_or_else(|e| {
        eprintln!("Couldn't tell which monitor EVE is on: {e:#}");
        None
    })
}

fn ask_hyprctl(what: &str) -> Result<Vec<Value>> {
    let out = run_hyprctl(&[what.into(), "-j".into()])?;
    serde_json::from_slice(&out).context("parse hyprctl's answer")
}

fn ask_hyprland() -> Result<Option<String>> {
    let (clients, monitors) = (ask_hyprctl("clients")?, ask_hyprctl("monitors")?);
    Ok(on_hyprland(&clients, &monitors, is_client))
}

/// It says so itself: from the left, the top, the right and the bottom.
fn taken_on_hyprland(monitors: &[Value]) -> HashMap<String, Taken> {
    let of = |m: &Value| {
        let long = |i: usize| i32::try_from(m["reserved"][i].as_i64()?).ok();
        let taken = Taken {
            left: long(0)?,
            top: long(1)?,
            right: long(2)?,
            bottom: long(3)?,
        };
        Some((m["name"].as_str()?.to_string(), taken))
    };
    monitors.iter().filter_map(of).collect()
}

/// What the workspace shown leaves of its output. Gaps around the windows
/// count too: there's no telling them from a bar.
fn taken_on_sway(tree: &Value) -> HashMap<String, Taken> {
    let of = |output: &Value| {
        let mut spaces = output["nodes"].as_array()?.iter();
        let shown = spaces.find(|s| s["name"] == output["current_workspace"])?;
        let long = |of: &Value, what: &str| i32::try_from(of["rect"][what].as_i64()?).ok();
        let far = |of: &Value, from: &str, by: &str| Some(long(of, from)? + long(of, by)?);
        let taken = Taken {
            left: long(shown, "x")? - long(output, "x")?,
            top: long(shown, "y")? - long(output, "y")?,
            right: far(output, "x", "width")? - far(shown, "x", "width")?,
            bottom: far(output, "y", "height")? - far(shown, "y", "height")?,
        };
        Some((output["name"].as_str()?.to_string(), taken))
    };
    let outputs = tree["nodes"].as_array().into_iter().flatten();
    outputs.filter_map(of).collect()
}

fn ask_sway() -> Result<Option<String>> {
    Ok(on_sway(&SwayManager::new()?.get_tree()?, is_client))
}

/// Whether a window, as the compositor describes it, is an EVE client's,
/// at the login screen included.
pub fn is_client(window: &Value) -> bool {
    let pid = window["pid"].as_u64().and_then(|p| u32::try_from(p).ok());
    pid.is_some_and(|p| p != 0 && pid_is_eve_client(p))
}

fn on_hyprland(
    windows: &[Value],
    monitors: &[Value],
    is_client: impl Fn(&Value) -> bool,
) -> Option<String> {
    let mut clients: Vec<&Value> = windows.iter().filter(|w| is_client(w)).collect();
    // 0 has the focus, 1 had it before, and so on.
    clients.sort_by_key(|w| w["focusHistoryID"].as_u64().unwrap_or(u64::MAX));
    let name = |client: &&Value| {
        let on = client["monitor"].as_i64()?;
        let monitor = monitors.iter().find(|m| m["id"].as_i64() == Some(on))?;
        Some(monitor["name"].as_str()?.to_string())
    };
    clients.iter().find_map(name)
}

fn on_sway(tree: &Value, is_client: impl Fn(&Value) -> bool) -> Option<String> {
    let outputs = last_focused_first(tree);
    // Where minimized windows go is an output, too, of that name.
    let outputs = outputs.into_iter().filter(|o| o["name"] != "__i3");
    let outputs: Vec<&Value> = outputs.collect();
    let shown = |w: &Value| w["visible"].as_bool() == Some(true) && is_client(w);
    let with = |wanted: &dyn Fn(&Value) -> bool| {
        let output = outputs.iter().find(|o| holds(o, wanted))?;
        Some(output["name"].as_str()?.to_string())
    };
    with(&shown).or_else(|| with(&is_client))
}

/// What's in a container of Sway's, the last focused first.
fn last_focused_first(node: &Value) -> Vec<&Value> {
    let all = |key: &str| node[key].as_array().into_iter().flatten();
    let order: Vec<&Value> = all("focus").collect();
    let mut inside: Vec<&Value> = all("nodes").chain(all("floating_nodes")).collect();
    inside.sort_by_key(|n| {
        order
            .iter()
            .position(|id| **id == n["id"])
            .unwrap_or(usize::MAX)
    });
    inside
}

fn holds(node: &Value, wanted: &dyn Fn(&Value) -> bool) -> bool {
    let inside = |key: &str| node[key].as_array().into_iter().flatten();
    wanted(node) || (inside("nodes").chain(inside("floating_nodes"))).any(|n| holds(n, wanted))
}

/// A monitor as XWayland has it.
struct Screen {
    name: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

fn ask_xwayland() -> Result<Option<String>> {
    let (conn, screen) = x11rb::connect(None).context("connect to XWayland")?;
    let root = conn.setup().roots[screen].root;
    let property = |window: u32, name: &str, of: AtomEnum| -> Result<Vec<u32>> {
        let atom = conn.intern_atom(false, name.as_bytes())?.reply()?.atom;
        let reply = conn.get_property(false, window, atom, of, 0, u32::MAX)?;
        Ok(reply.reply()?.value32().into_iter().flatten().collect())
    };
    let active = property(root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)?;
    // From the bottom to the top.
    let stacked = property(root, "_NET_CLIENT_LIST_STACKING", AtomEnum::WINDOW)?;
    let is_client = |window: &u32| {
        let pid = property(*window, "_NET_WM_PID", AtomEnum::CARDINAL).unwrap_or_default();
        pid.first().is_some_and(|&p| p != 0 && pid_is_eve_client(p))
    };
    let mut windows = active.into_iter().chain(stacked.into_iter().rev());
    let Some(client) = windows.find(|w| *w != 0 && is_client(w)) else {
        return Ok(None);
    };
    let size = conn.get_geometry(client)?.reply()?;
    let at = conn.translate_coordinates(client, root, 0, 0)?.reply()?;
    let middle = (
        i32::from(at.dst_x) + i32::from(size.width) / 2,
        i32::from(at.dst_y) + i32::from(size.height) / 2,
    );
    let mut screens = Vec::new();
    for monitor in conn.randr_get_monitors(root, true)?.reply()?.monitors {
        let name = conn.get_atom_name(monitor.name)?.reply()?.name;
        screens.push(Screen {
            name: String::from_utf8_lossy(&name).into_owned(),
            x: monitor.x.into(),
            y: monitor.y.into(),
            width: monitor.width.into(),
            height: monitor.height.into(),
        });
    }
    Ok(screen_at(&screens, middle))
}

fn screen_at(screens: &[Screen], (x, y): (i32, i32)) -> Option<String> {
    let inside =
        |s: &&Screen| (s.x..s.x + s.width).contains(&x) && (s.y..s.y + s.height).contains(&y);
    screens.iter().find(inside).map(|s| s.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn eve(window: &Value) -> bool {
        window["eve"].as_bool() == Some(true)
    }

    #[test]
    fn hyprland_knows_which_was_focused_last() {
        let window = |eve: bool, monitor: i64, focused: u64| json!({"eve": eve, "monitor": monitor, "focusHistoryID": focused});
        let monitors = [
            json!({"id": 0, "name": "DP-1"}),
            json!({"id": 2, "name": "DP-3"}),
        ];
        let on = |windows: &[Value]| on_hyprland(windows, &monitors, eve);
        let browser = window(false, 0, 0);
        let windows = [browser.clone(), window(true, 0, 4), window(true, 2, 1)];
        assert_eq!(on(&windows).as_deref(), Some("DP-3"));
        // One on a monitor that's gone.
        let windows = [window(true, 7, 1), window(true, 0, 4)];
        assert_eq!(on(&windows).as_deref(), Some("DP-1"));
        assert_eq!(on(&[browser]), None);
        assert_eq!(on(&[]), None);
    }

    #[test]
    fn sway_knows_the_output_focused_last() {
        let window = |id: u32, eve: bool, visible: bool| json!({"id": id, "type": "con", "eve": eve, "visible": visible});
        let output = |id: u32, name: &str, windows: Vec<Value>| {
            let space =
                json!({"id": id + 1, "type": "workspace", "nodes": [], "floating_nodes": windows});
            json!({"id": id, "type": "output", "name": name, "nodes": [space]})
        };
        let on = |focus: [u32; 3], a: Vec<Value>, b: Vec<Value>| {
            let minimized = output(10, "__i3", vec![window(12, true, false)]);
            let nodes = [minimized, output(20, "DP-1", a), output(30, "DP-2", b)];
            on_sway(&json!({"focus": focus, "nodes": nodes}), eve)
        };
        let client = |id: u32| window(id, true, true);
        let both = |focus| on(focus, vec![client(22)], vec![client(32)]);
        assert_eq!(both([30, 20, 10]).as_deref(), Some("DP-2"));
        assert_eq!(both([20, 30, 10]).as_deref(), Some("DP-1"));
        // Behind others there, seen here.
        let hidden = on(
            [20, 30, 10],
            vec![window(22, true, false)],
            vec![client(32)],
        );
        assert_eq!(hidden.as_deref(), Some("DP-2"));
        let hidden = on([20, 30, 10], vec![window(22, true, false)], vec![]);
        assert_eq!(hidden.as_deref(), Some("DP-1"));
        // Only a minimized one: there's no telling.
        assert_eq!(
            on([10, 20, 30], vec![window(22, false, true)], vec![]),
            None
        );
    }

    #[test]
    fn bars_take_room_from_a_monitor() {
        let taken = Taken {
            top: 40,
            right: 100,
            ..Taken::default()
        };
        let there = HashMap::from([("DP-1".to_string(), taken)]);
        let monitors = [json!({"name": "DP-1", "reserved": [0, 40, 100, 0]})];
        assert_eq!(taken_on_hyprland(&monitors), there);
        let rect = |x, y, w, h| json!({"x": x, "y": y, "width": w, "height": h});
        let spaces = [
            json!({"name": "1", "rect": rect(0, 0, 0, 0)}),
            json!({"name": "2", "rect": rect(1920, 40, 3740, 2120)}),
        ];
        let output = json!({"name": "DP-1", "current_workspace": "2", "nodes": spaces,
            "rect": rect(1920, 0, 3840, 2160)});
        // Where minimized windows go is no monitor.
        let minimized = json!({"name": "__i3", "nodes": []});
        let tree = json!({"nodes": [minimized, output]});
        assert_eq!(taken_on_sway(&tree), there);
    }

    #[test]
    fn xwayland_knows_where_a_window_is() {
        let screen = |name: &str, x: i32| Screen {
            name: name.into(),
            x,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let screens = [screen("DP-1", 0), screen("DP-2", 1920)];
        assert_eq!(screen_at(&screens, (1919, 500)).as_deref(), Some("DP-1"));
        assert_eq!(screen_at(&screens, (1920, 500)).as_deref(), Some("DP-2"));
        assert_eq!(screen_at(&screens, (100, 2000)), None);
    }
}
