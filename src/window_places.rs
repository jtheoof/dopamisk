//! Where the compositor has Dopamisk's windows, and having it open them
//! there again without the focus, which may be in the middle of a fight.
//! Hyprland does both. Sway only leaves the focus where it is; elsewhere a
//! window opens as any other.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::open_windows::{Floating, Place};
use crate::panel::APP_ID;
use crate::wayland_backends::{run_hyprctl, SwayManager};
use crate::window_manager::{
    detect_display_server, detect_wayland_compositor, DisplayServer, WaylandCompositor,
};

/// What Sway sees for a moment instead, to leave the focus where it is: its
/// rules can't be taken back, so they mustn't fit a window opened by hand.
const APP_ID_AGAIN: &str = "dopamisk-again";
/// The same for one that takes the place of another, out of view until then:
/// see `hand_over`.
pub const APP_ID_RESTART: &str = "dopamisk-restart";
/// Hyprland's workspace for those: no window is to be opened there again.
pub const HIDDEN: &str = "special:dopamisk-restart";
/// How long Hyprland's rules are for at most, in ms, if [`wait_for`]
/// never ends them: for windows opened by hand later they would be wrong.
const RULES_MS: u32 = 20_000;

pub fn compositor() -> Option<WaylandCompositor> {
    (detect_display_server() == DisplayServer::Wayland).then(detect_wayland_compositor)
}

/// What a window opened again starts as, or one that `takes_over` another's
/// place. If it's not [`APP_ID`], it's to be that once it's in its place.
pub fn first_app_id(takes_over: bool) -> &'static str {
    match compositor() {
        Some(WaylandCompositor::Sway) if takes_over => APP_ID_RESTART,
        Some(WaylandCompositor::Sway) => APP_ID_AGAIN,
        _ => APP_ID,
    }
}

/// Where this process has its windows, by their titles. None where that
/// can't be told, or be used. Not for the UI thread.
pub fn look() -> Option<HashMap<String, Place>> {
    if compositor() != Some(WaylandCompositor::Hyprland) {
        return None;
    }
    let windows = ask("clients").ok()?;
    let monitors = ask("monitors").ok()?;
    Some(places(&windows, &monitors, std::process::id()))
}

/// A list Hyprland has: "clients", "monitors".
pub fn ask(what: &str) -> Result<Vec<Value>> {
    let out = run_hyprctl(&[what.into(), "-j".into()])?;
    serde_json::from_slice(&out).context("hyprctl said something else")
}

fn places(windows: &[Value], monitors: &[Value], pid: u32) -> HashMap<String, Place> {
    let of = |window: &Value| {
        let monitor = monitors.iter().find(|m| m["id"] == window["monitor"])?;
        let workspace = window["workspace"]["name"].as_str()?;
        // Full screen, it has another place and size than when it's not.
        let full = window["fullscreen"].as_u64() != Some(0);
        let floats = window["floating"].as_bool()?;
        if workspace.is_empty() || workspace == HIDDEN || (floats && full) {
            return None;
        }
        let floating = match floats {
            true => Some(Floating {
                x: window["at"][0].as_i64()? - monitor["x"].as_i64()?,
                y: window["at"][1].as_i64()? - monitor["y"].as_i64()?,
                w: window["size"][0].as_i64()?,
                h: window["size"][1].as_i64()?,
                pinned: window["pinned"].as_bool().unwrap_or(false),
            }),
            false => None,
        };
        let place = Place {
            workspace: workspace.to_string(),
            monitor: monitor["name"].as_str()?.to_string(),
            floating,
        };
        Some((window["title"].as_str()?.to_string(), place))
    };
    let own = windows
        .iter()
        .filter(|w| w["pid"].as_u64() == Some(pid.into()));
    own.filter_map(of).collect()
}

/// Have the windows with these titles, about to be opened, open where they
/// were, without the focus.
pub fn open_again(windows: &[(String, Option<Place>)]) -> Result<()> {
    match compositor() {
        Some(WaylandCompositor::Hyprland) => eval(&rules(windows)),
        Some(WaylandCompositor::Sway) => {
            swaymsg(&format!(r#"no_focus [app_id="^{APP_ID_AGAIN}$"]"#))
        }
        _ => Ok(()),
    }
}

/// Wait until `count` windows of this process are on the screen, or a while,
/// then have the next one open as any other. Whether some of them aren't
/// [`APP_ID`] yet.
pub fn wait_for(count: usize) -> bool {
    let compositor = compositor();
    let shown = || match compositor {
        Some(WaylandCompositor::Hyprland) => {
            let own = |w: &&Value| w["pid"].as_u64() == Some(std::process::id().into());
            ask("clients").map(|all| all.iter().filter(own).count())
        }
        Some(WaylandCompositor::Sway) => SwayManager.get_tree().map(|tree| again_in(&tree)),
        _ => Ok(count),
    };
    let end = Instant::now() + Duration::from_millis(RULES_MS.into());
    while Instant::now() < end && shown().is_ok_and(|n| n < count) {
        std::thread::sleep(Duration::from_millis(100));
    }
    if compositor == Some(WaylandCompositor::Hyprland) {
        end_rules();
    }
    first_app_id(false) != APP_ID
}

/// How many windows of this process in Sway's tree are opened again.
fn again_in(node: &Value) -> usize {
    let again = [APP_ID_AGAIN, APP_ID_RESTART];
    let is = again.iter().any(|id| node["app_id"] == *id) && node["pid"] == std::process::id();
    let below = [&node["nodes"], &node["floating_nodes"]];
    let below = below.into_iter().filter_map(Value::as_array).flatten();
    usize::from(is) + below.map(again_in).sum::<usize>()
}

fn end_rules() {
    if let Err(e) = eval("if dopamisk_again then dopamisk_again() end") {
        eprintln!("Panel: Hyprland still has the rules for the windows: {e:#}");
    }
}

/// Have Sway do something.
pub fn swaymsg(what: &str) -> Result<()> {
    let done = std::process::Command::new("swaymsg")
        .args(["--", what])
        .output()?;
    let said = String::from_utf8_lossy(&done.stderr);
    anyhow::ensure!(done.status.success(), "swaymsg failed: {}", said.trim());
    Ok(())
}

/// Run Lua in Hyprland. An error from before 0.57, which had none.
pub fn eval(lua: &str) -> Result<()> {
    let out = run_hyprctl(&["eval".into(), lua.into()]);
    // Without the whole script in it.
    let out = out.map_err(|e| anyhow::anyhow!(e.to_string().replace(lua, "...")))?;
    let said = String::from_utf8_lossy(&out);
    anyhow::ensure!(said.trim() == "ok", "Hyprland said {:?}", said.trim());
    Ok(())
}

/// A rule for each window, and `dopamisk_again` to end them.
fn rules(windows: &[(String, Option<Place>)]) -> String {
    let mut lua = "local rules = {}\n".to_string();
    for (i, (title, place)) in windows.iter().enumerate() {
        let mut then = String::new();
        if let Some(place) = place {
            // "silent": the workspace in view stays, and so does the focus.
            let monitor = text(&format!("{} silent", place.monitor));
            then += &format!(", monitor = {monitor}");
            if let Some(workspace) = selector(&place.workspace) {
                then += &format!(", workspace = {}", text(&format!("{workspace} silent")));
            }
            then += &format!(", float = {}", place.floating.is_some());
            if let Some(Floating { x, y, w, h, pinned }) = place.floating {
                then += &format!(", move = {{ {x}, {y} }}, size = {{ {w}, {h} }}");
                if pinned {
                    then += ", pin = true";
                }
            }
        }
        lua += &format!(
            "rules[{n}] = hl.window_rule({{ name = \"dopamisk-again-{n}\", \
             match = {{ class = \"^{APP_ID}$\", title = {title} }}, no_initial_focus = true{then} }})\n",
            n = i + 1,
            title = text(&format!("^{}$", plain(title))),
        );
    }
    lua + &format!(
        "local this = {{}}\n\
         dopamisk_reopens = this\n\
         dopamisk_again = function() \
         for _, rule in ipairs(rules) do rule:set_enabled(false) end end\n\
         hl.timer(function() if dopamisk_reopens == this then dopamisk_again() end end, {{ timeout = {RULES_MS}, type = \"oneshot\" }})"
    )
}

/// How a rule names a workspace. None if it can't.
fn selector(workspace: &str) -> Option<String> {
    if workspace.contains(' ') {
        return None;
    }
    let known = workspace.parse::<u32>().is_ok()
        || workspace == "special"
        || workspace.starts_with("special:");
    Some(match known {
        true => workspace.to_string(),
        false => format!("name:{workspace}"),
    })
}

/// A title as a regular expression.
fn plain(title: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || c == ' ' || c == '-';
    title
        .chars()
        .map(|c| if is_plain(c) { c } else { '.' })
        .collect()
}

/// A Lua string.
fn text(text: &str) -> String {
    let mut lua = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => lua.extend(['\\', c]),
            c if c.is_control() => {}
            c => lua.push(c),
        }
    }
    lua + "\""
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn window(title: &str, more: Value) -> Value {
        let mut window = json!({
            "title": title, "pid": 7, "monitor": 1, "workspace": { "name": "3" },
            "at": [1940, 60], "size": [600, 400],
            "floating": false, "pinned": false, "fullscreen": 0,
        });
        let more = more.as_object().unwrap().clone();
        window.as_object_mut().unwrap().extend(more);
        window
    }

    #[test]
    fn a_place_is_told_from_its_monitor() {
        let monitors = [
            json!({ "id": 0, "name": "DP-1", "x": 0, "y": 0 }),
            json!({ "id": 1, "name": "DP-2", "x": 1920, "y": 0 }),
        ];
        let windows = [
            window("Dopamisk - Map", json!({})),
            window("Dopamisk - Intel", json!({ "floating": true })),
            window(
                "Dopamisk - Mining",
                json!({ "floating": true, "fullscreen": 2 }),
            ),
            window("Dopamisk", json!({ "pid": 8 })),
            window(
                "Dopamisk - Assets",
                json!({ "workspace": { "name": HIDDEN } }),
            ),
        ];
        let found = places(&windows, &monitors, 7);
        assert_eq!(found.len(), 2);
        let map = &found["Dopamisk - Map"];
        assert_eq!((&*map.workspace, &*map.monitor), ("3", "DP-2"));
        assert_eq!(map.floating, None);
        let intel = found["Dopamisk - Intel"].floating.unwrap();
        assert_eq!((intel.x, intel.y, intel.w, intel.h), (20, 60, 600, 400));
    }

    #[test]
    fn hyprland_is_told_the_place_but_not_to_go_there() {
        let place = Place {
            workspace: "3".into(),
            monitor: "DP-2".into(),
            floating: None,
        };
        let lua = rules(&[
            ("Dopamisk - Map".into(), Some(place)),
            ("Dopamisk".into(), None),
        ]);
        assert!(lua.contains(
            r#"match = { class = "^dopamisk$", title = "^Dopamisk - Map$" }, no_initial_focus = true, monitor = "DP-2 silent", workspace = "3 silent", float = false })"#
        ));
        assert!(lua.contains(
            r#"match = { class = "^dopamisk$", title = "^Dopamisk$" }, no_initial_focus = true })"#
        ));
    }

    #[test]
    fn names_stay_what_they_are() {
        assert_eq!(selector("12").unwrap(), "12");
        assert_eq!(selector("web").unwrap(), "name:web");
        assert_eq!(selector("special:magic").unwrap(), "special:magic");
        assert_eq!(selector("two words"), None);
        assert_eq!(text("a\"b\\c\n"), r#""a\"b\\c""#);
        assert_eq!(plain("What? (now)"), "What. .now.");
    }
}
