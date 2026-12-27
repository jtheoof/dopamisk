//! `dopamisk restart` on Hyprland and Sway: the new windows take the very places of
//! the old ones, tiles included, and no other window moves.
//!
//! Both can swap two windows, wherever they are, so both have to be
//! there for a moment. But never do two Dopamisks act:
//!
//! 1. The old one saves everything and says so ([`ask_to_save`]).
//! 2. The new one starts, and before anything else it stops the old one with
//!    SIGSTOP ([`freeze`]), which never goes on. Its windows stay in view.
//! 3. The new one reads what was saved. Its windows open hidden, on a
//!    special workspace or Sway's scratchpad.
//! 4. The compositor swaps them all at once, between two frames.
//! 5. The old one is killed.
//!
//! The process of the command sees to it ([`swap`]). Whatever fails before the
//! new windows are there ends in a restart without any of this. If the command
//! is killed, either the old one was never stopped and goes on, or the new one
//! is there and does the rest itself ([`see_off`]).

use std::collections::HashMap;
use std::process::Command;
use std::sync::Once;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use nix::sys::signal::{self, SigHandler, Signal};
use nix::unistd::Pid;
use serde_json::Value;

use crate::ipc;
use crate::panel::APP_ID;
use crate::panel_bridge::SAVING;
use crate::preview_common::{MAIN_TITLE, WINDOW_TITLE_PREFIX};
use crate::wayland_backends::SwayManager;
use crate::window_manager::WaylandCompositor;
use crate::window_places::{ask, compositor, eval, swaymsg, APP_ID_RESTART, HIDDEN};

/// The command that starts the new one, with the old one's process ID. Only
/// for [`swap`].
pub const COMMAND: &str = "take-over";
/// How long a restart waits for what's being written.
const WRITING: Duration = Duration::from_secs(10);
/// How long the new one has to start and to open its windows. The old ones are
/// frozen meanwhile, and Hyprland asks about a window that's frozen for longer.
const OPENING: Duration = Duration::from_secs(6);
/// How long after the answer the old one has to be stopped: it does nothing
/// for 3 s, then goes on.
const FREEZING: Duration = Duration::from_secs(2);
/// How long after the last new window no other is expected.
const QUIET: Duration = Duration::from_secs(2);
/// When the new one does the rest itself.
const AT_LAST: Duration = Duration::from_secs(7);

/// What the running Dopamisk says to [`ask_to_save`].
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// All is saved, by the one with this process ID, which does no more.
    Saved(i32),
    /// It's writing what mustn't be left half done.
    Busy,
    /// There's none, it's an older version, or it couldn't in time.
    No,
}

/// Ask the running Dopamisk to save everything, and to do nothing more. Waits
/// for a while if it's writing.
pub fn ask_to_save() -> Answer {
    let end = Instant::now() + WRITING;
    loop {
        match ask_once() {
            Answer::Busy if Instant::now() < end => std::thread::sleep(Duration::from_millis(200)),
            answer => return answer,
        }
    }
}

fn ask_once() -> Answer {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ipc::request("hand-over"));
    });
    let reply = rx.recv_timeout(SAVING + Duration::from_secs(1));
    match reply {
        Ok(Ok(reply)) => match answer(&reply) {
            Answer::Saved(pid) if !crate::other_instances().contains(&pid) => Answer::No,
            answer => answer,
        },
        _ => Answer::No,
    }
}

fn answer(reply: &str) -> Answer {
    let pid = reply.strip_prefix("ok ").and_then(|pid| pid.parse().ok());
    match pid {
        Some(pid) => Answer::Saved(pid),
        None if reply == "busy" => Answer::Busy,
        None => Answer::No,
    }
}

/// In the new Dopamisk, before it reads anything: stop the `old` one for good.
pub fn freeze(old: i32) -> Result<()> {
    ensure!(
        crate::other_instances().contains(&old),
        "{old} isn't a Dopamisk"
    );
    let pid = Pid::from_raw(old);
    signal::kill(pid, Signal::SIGSTOP)?;
    let end = Instant::now() + Duration::from_millis(500);
    while !is_there(old) {
        if Instant::now() > end {
            let _ = signal::kill(pid, Signal::SIGCONT);
            bail!("the old Dopamisk doesn't stop");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    // Nobody is to reach it now.
    ipc::remove_socket();
    let _ = std::fs::remove_file(crate::paths::lock_file_path());
    Ok(())
}

/// Kill a Dopamisk that was stopped, and nothing else.
fn kill(pid: i32) {
    if is_there(pid) && crate::other_instances().contains(&pid) {
        let _ = signal::kill(Pid::from_raw(pid), Signal::SIGKILL);
    }
}

/// What the kernel says of a process, from its state on.
fn stat(pid: i32) -> Option<Vec<String>> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_name = stat.rsplit_once(") ")?.1;
    Some(after_name.split(' ').map(String::from).collect())
}

/// Whether the old Dopamisk is still there, stopped.
pub fn is_there(old: i32) -> bool {
    stat(old).is_some_and(|stat| stat[0] == "T")
}

/// Before a start: clear a Dopamisk that was stopped for another one, if that
/// one and the command were both killed. Not one stopped in a terminal.
pub fn clear_left() {
    let others = crate::other_instances();
    let is_left = |pid: &i32| {
        let no_terminal = |stat: Vec<String>| stat.get(4).is_some_and(|tty| tty == "0");
        is_there(*pid) && stat(*pid).is_some_and(no_terminal)
    };
    if !others.is_empty() && others.iter().all(is_left) {
        others.into_iter().for_each(kill);
        ipc::remove_socket();
    }
}

/// Ctrl+C and the like do nothing while this is there. A handler, as the new
/// Dopamisk would inherit it if they were ignored.
struct Undisturbed;

const ENDS: [Signal; 3] = [Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP];

impl Undisturbed {
    fn new() -> Undisturbed {
        extern "C" fn go_on(_: nix::libc::c_int) {}
        for ends in ENDS {
            // SAFETY: the handler does nothing.
            let _ = unsafe { signal::signal(ends, SigHandler::Handler(go_on)) };
        }
        Undisturbed
    }
}

impl Drop for Undisturbed {
    fn drop(&mut self) {
        for ends in ENDS {
            // SAFETY: it's no handler of ours any more.
            let _ = unsafe { signal::signal(ends, SigHandler::SigDfl) };
        }
    }
}

/// Start the new Dopamisk with its windows in the places of those of `old`,
/// which has saved everything. True if the new one runs, and `old` is gone.
/// False if there's nothing to swap, or no way to, and an error if it failed:
/// what still runs then is to be stopped, and a new one started.
pub fn swap(old: i32) -> Result<bool> {
    let answered = Instant::now();
    let Some(desktop) = Desktop::here() else {
        return Ok(false);
    };
    let titles: Vec<String> = windows_of(old, &desktop.windows()?).into_keys().collect();
    if titles.is_empty() {
        return Ok(false);
    }
    let _undisturbed = Undisturbed::new();
    let opened = desktop.hide_new().and_then(|()| {
        let end = Instant::now() + OPENING;
        for other in crate::other_instances() {
            if other != old {
                let _ = signal::kill(Pid::from_raw(other), Signal::SIGKILL);
            }
        }
        start_new(old, answered + FREEZING, end)?;
        wait_for(old, &titles, desktop, end)
    });
    let swapped = match opened {
        Ok(new) => desktop.swap(old, &new),
        Err(e) => {
            desktop.stop_hiding();
            return Err(e);
        }
    };
    if let Err(e) = swapped {
        // The new one brings those that are still hidden into view.
        eprintln!("Some windows may be in other places: {e:#}");
        desktop.stop_hiding();
    }
    kill(old);
    Ok(true)
}

/// Start the new Dopamisk. It has stopped the `old` one after this, which it
/// has to do before `goes_on`.
fn start_new(old: i32, goes_on: Instant, end: Instant) -> Result<()> {
    ensure!(Instant::now() < goes_on, "it took too long");
    // As this one was started, so that they have the same name.
    let this = std::env::args_os().next().context("no program name")?;
    let mut new = Command::new(this)
        .args([COMMAND, &old.to_string()])
        .spawn()?;
    loop {
        if let Some(status) = new.try_wait()? {
            ensure!(status.success(), "the new Dopamisk didn't start: {status}");
            return Ok(());
        }
        let now = Instant::now();
        if now > end || (now > goes_on && !is_there(old)) {
            let _ = new.kill();
            let _ = new.wait();
            bail!("the new Dopamisk doesn't start");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The desktops where it works.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Desktop {
    /// 0.57 or later.
    Hyprland,
    Sway,
}

impl Desktop {
    fn here() -> Option<Desktop> {
        match compositor()? {
            WaylandCompositor::Hyprland => eval("return 1").ok().map(|()| Desktop::Hyprland),
            WaylandCompositor::Sway => Some(Desktop::Sway),
            _ => None,
        }
    }

    /// Every window, with its "title" and its "pid".
    fn windows(self) -> Result<Vec<Value>> {
        match self {
            Desktop::Hyprland => ask("clients"),
            Desktop::Sway => {
                let mut all = Vec::new();
                leaves(&SwayManager.get_tree()?, &mut all);
                Ok(all)
            }
        }
    }

    /// Have Dopamisk's windows open out of view for now.
    fn hide_new(self) -> Result<()> {
        match self {
            Desktop::Hyprland => eval(&hide_new()),
            // Rules that fit nothing else: Sway keeps them.
            Desktop::Sway => {
                let new = format!(r#"[app_id="^{APP_ID_RESTART}$"]"#);
                swaymsg(&format!("no_focus {new}"))?;
                swaymsg(&format!("for_window {new} floating enable"))?;
                swaymsg(&format!("for_window {new} move scratchpad"))
            }
        }
    }

    /// Undo that, for windows still to come. Sway's rules fit no other.
    fn stop_hiding(self) {
        if self == Desktop::Hyprland {
            let rule = "if dopamisk_restart then dopamisk_restart:set_enabled(false) end";
            if let Err(e) = eval(rule) {
                eprintln!("Windows may open out of view for a moment: {e:#}");
            }
        }
    }

    /// Bring this process's windows that are still hidden into view.
    fn show_own(self) -> Result<()> {
        let own = std::process::id();
        match self {
            Desktop::Hyprland => eval(&show(own)),
            Desktop::Sway => {
                let moves = show_on_sway(&SwayManager.get_tree()?, own);
                (moves.iter()).try_for_each(|one| swaymsg(one))
            }
        }
    }

    fn swap(self, old: i32, new: &HashMap<String, Value>) -> Result<()> {
        let all = self.windows()?;
        let was = windows_of(old, &all);
        match self {
            Desktop::Hyprland => eval(&swap_all(&was, new, run_active().as_deref())),
            Desktop::Sway => swaymsg(&swap_on_sway(&was, new, &all)),
        }
    }
}

/// The windows in Sway's tree, with a "title" as Hyprland's have, and
/// whether they're a "tab".
fn leaves(node: &Value, all: &mut Vec<Value>) {
    if node["pid"].is_u64() {
        let mut window = node.clone();
        window["title"] = node["name"].clone();
        all.push(window);
    }
    let tabs = node["layout"] == "tabbed" || node["layout"] == "stacked";
    let below = [&node["nodes"], &node["floating_nodes"]];
    for node in below.into_iter().filter_map(Value::as_array).flatten() {
        let from = all.len();
        leaves(node, all);
        if let (true, [window]) = (tabs, &mut all[from..]) {
            window["tab"] = true.into();
        }
    }
}

/// As [`swap_all`], for Sway, which does all of one message at once. It
/// moves the focus with a swap: it's put back in the same message, and no
/// window hears of it.
fn swap_on_sway(
    old: &HashMap<String, Value>,
    new: &HashMap<String, Value>,
    all: &[Value],
) -> String {
    let mut focus = all
        .iter()
        .find(|w| w["focused"] == true)
        .and_then(|w| w["id"].as_i64());
    let mut titles: Vec<&String> = old.keys().filter(|t| new.contains_key(*t)).collect();
    titles.sort();
    let mut swaps = Vec::new();
    for title in titles {
        let ids = (old[title]["id"].as_i64(), new[title]["id"].as_i64());
        let (Some(from), Some(to)) = ids else {
            continue;
        };
        swaps.push(format!("[con_id={to}] swap container with con_id {from}"));
        // It floated till now, and may have had none.
        let border = match (
            old[title]["border"].as_str(),
            &old[title]["current_border_width"],
        ) {
            (Some(kind @ ("normal" | "pixel")), width) if width.is_u64() => {
                format!("{kind} {width}")
            }
            (Some(kind @ ("none" | "csd")), _) => kind.to_string(),
            _ => String::new(),
        };
        if !border.is_empty() {
            swaps.push(format!("[con_id={to}] border {border}"));
        }
        if focus == Some(from) {
            focus = Some(to);
        }
    }
    // The one swapped is the tab in view now.
    for tab in all
        .iter()
        .filter(|w| w["tab"] == true && w["visible"] == true)
    {
        let new = tab["title"].as_str().and_then(|title| new.get(title));
        let new = new.filter(|_| old.values().any(|w| w["id"] == tab["id"]));
        let id = &new.unwrap_or(tab)["id"];
        swaps.push(format!("[con_id={id}] focus"));
    }
    swaps.extend(focus.map(|id| format!("[con_id={id}] focus")));
    swaps.join("; ")
}

fn run_active() -> Option<String> {
    let out = crate::wayland_backends::run_hyprctl(&["activewindow".into(), "-j".into()]).ok()?;
    let window: Value = serde_json::from_slice(&out).ok()?;
    Some(window["address"].as_str()?.to_string())
}

/// Dopamisk's windows of the process `pid`, by title.
fn windows_of(pid: i32, all: &[Value]) -> HashMap<String, Value> {
    named(all.iter().filter(|w| w["pid"].as_i64() == Some(pid.into())))
}

fn named<'a>(windows: impl Iterator<Item = &'a Value>) -> HashMap<String, Value> {
    let title = |w: &'a Value| w["title"].as_str().filter(|t| is_ours(t));
    windows
        .filter_map(|w| Some((title(w)?.to_string(), w.clone())))
        .collect()
}

fn is_ours(title: &str) -> bool {
    title == MAIN_TITLE || title.starts_with(WINDOW_TITLE_PREFIX)
}

/// The new windows, once there's one for each of `titles`, or no more seem to
/// come: another version may have other titles. An error if there's none, or
/// the new Dopamisk is gone.
fn wait_for(
    old: i32,
    titles: &[String],
    desktop: Desktop,
    end: Instant,
) -> Result<HashMap<String, Value>> {
    let (mut count, mut since) = (0, Instant::now());
    loop {
        let runs: Vec<i32> = crate::other_instances();
        let runs: Vec<i32> = runs.into_iter().filter(|pid| *pid != old).collect();
        let all = desktop.windows()?;
        let is_new = |w: &&Value| runs.iter().any(|pid| w["pid"] == *pid);
        let new = named(all.iter().filter(is_new));
        if titles.iter().all(|t| new.contains_key(t)) {
            return Ok(new);
        }
        if runs.is_empty() {
            // The plain restart that follows moves its log there.
            let logs = crate::paths::log_dir().join("stderr.log.old");
            bail!("the new Dopamisk ended at once: see {}", logs.display());
        }
        if new.len() != count {
            (count, since) = (new.len(), Instant::now());
        }
        let is_late = Instant::now() > end;
        if count > 0 && (is_late || since.elapsed() > QUIET) {
            return Ok(new);
        }
        ensure!(!is_late, "the new Dopamisk opened no window");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Have Dopamisk's windows open out of view for now.
fn hide_new() -> String {
    // The timer of an earlier restart may still run.
    format!(
        "dopamisk_restart = hl.window_rule({{ name = \"dopamisk-restart\", \
         match = {{ class = \"^{APP_ID}$\", title = \"^{MAIN_TITLE}( - .*)?$\" }}, workspace = \"{HIDDEN} silent\", \
         float = true, no_initial_focus = true, no_anim = true }})\n\
         dopamisk_restarts = (dopamisk_restarts or 0) + 1\n\
         local this = dopamisk_restarts\n\
         hl.timer(function() \
         if this == dopamisk_restarts then dopamisk_restart:set_enabled(false) end end, \
         {{ timeout = {}, type = \"oneshot\" }})",
        (OPENING + Duration::from_secs(1)).as_millis()
    )
}

/// The Lua that brings the hidden windows of a process into view: tiles on the
/// workspace in view, as any that opens, but without the focus.
fn show(pid: u32) -> String {
    format!(
        r#"for _, w in ipairs(hl.get_windows()) do
  if w.pid == {pid} and w.workspace and w.workspace.name == "{HIDDEN}" then
    local window = "address:" .. w.address
    hl.dispatch(hl.dsp.window.move({{ workspace = "e+0", follow = false, window = window }}))
    hl.dispatch(hl.dsp.window.float({{ action = "disable", window = window }}))
  end
end"#
    )
}

/// The same for Sway, a message for each: one that fails is no reason to leave
/// out the others.
fn show_on_sway(tree: &Value, pid: u32) -> Vec<String> {
    fn scratchpad(node: &Value) -> Option<&Value> {
        if node["name"] == "__i3_scratch" {
            return Some(node);
        }
        node["nodes"].as_array()?.iter().find_map(scratchpad)
    }
    let mut hidden = Vec::new();
    if let Some(scratchpad) = scratchpad(tree) {
        leaves(scratchpad, &mut hidden);
    }
    let own = |w: &&Value| w["pid"] == pid && w["app_id"] == APP_ID_RESTART;
    let ids = hidden.iter().filter(own).filter_map(|w| w["id"].as_i64());
    let show = |id| {
        format!("[con_id={id}] move container to workspace current; [con_id={id}] floating disable")
    };
    ids.map(show).collect()
}

/// The Lua that puts each window of `new` in the place of the one of `old`
/// with its title. `active` is the address of the one with the focus.
fn swap_all(
    old: &HashMap<String, Value>,
    new: &HashMap<String, Value>,
    active: Option<&str>,
) -> String {
    let mut swaps = String::new();
    // The last tile swapped keeps the size it had with no border and no gaps
    // until it's laid out again.
    let mut again = String::new();
    let mut titles: Vec<&String> = old.keys().filter(|t| new.contains_key(*t)).collect();
    titles.sort();
    for title in titles {
        let (was, is) = (&old[title], &new[title]);
        let (Some(from), Some(to)) = (address(was), address(is)) else {
            continue;
        };
        let full = was["fullscreen"].as_u64().unwrap_or(0);
        let grouped = was["grouped"].as_array().is_some_and(|g| !g.is_empty());
        let floats = was["floating"] == true;
        if full > 0 {
            swaps += &format!("full({from}, 0, 0)\n");
        }
        if grouped {
            swaps += &format!("join({from}, {to})\n");
        } else {
            swaps += &format!("swap({from}, {to})\n");
            if floats {
                let n = |what: &str, i: usize| was[what][i].as_i64().unwrap_or(0);
                swaps += &format!(
                    "place({to}, {}, {}, {}, {})\n",
                    n("at", 0),
                    n("at", 1),
                    n("size", 0),
                    n("size", 1)
                );
            }
            if was["pinned"] == true {
                swaps += &format!("pin({to})\n");
            }
        }
        if full > 0 {
            let client = was["fullscreenClient"].as_u64().unwrap_or(0);
            swaps += &format!("full({to}, {full}, {client})\n");
        }
        if active.is_some() && active == was["address"].as_str() {
            // Or killing the old one would leave the focus to chance.
            swaps += &format!("focus({to})\n");
        }
        if !floats && full == 0 && !grouped {
            again += &format!("lay({to})\n");
        }
    }
    format!(
        "{HELPERS}\nlocal warps = hl.get_config(\"cursor.no_warps\")\n\
         hl.config({{ cursor = {{ no_warps = true }} }})\n\
         local ok, err = pcall(function()\n{swaps}{again}end)\n\
         hl.config({{ cursor = {{ no_warps = warps }} }})\n\
         {STILL}\n\
         dopamisk_restart:set_enabled(false)\n\
         if not ok then error(err) end"
    )
}

/// A window's address as a Lua string, if it's one.
fn address(window: &Value) -> Option<String> {
    let hex = window["address"].as_str()?.strip_prefix("0x")?;
    let fits = !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit());
    fits.then(|| format!("\"address:0x{hex}\""))
}

const HELPERS: &str = r#"local function full(w, i, c) hl.dispatch(hl.dsp.window.fullscreen_state({ internal = i, client = c, window = w })) end
local function swap(from, to) hl.dispatch(hl.dsp.window.swap({ window = from, target = to })) end
local function place(w, x, y, width, height)
  hl.dispatch(hl.dsp.window.resize({ x = width, y = height, window = w }))
  hl.dispatch(hl.dsp.window.move({ x = x, y = y, window = w }))
end
local function pin(w) hl.dispatch(hl.dsp.window.pin({ action = "enable", window = w })) end
local function focus(w) hl.dispatch(hl.dsp.focus({ window = w })) end
local function lay(w)
  hl.dispatch(hl.dsp.window.pseudo({ action = "enable", window = w }))
  hl.dispatch(hl.dsp.window.pseudo({ action = "disable", window = w }))
end
local function join(from, to)
  local old, new = hl.get_window(from), hl.get_window(to)
  local group = old.group
  local shown = group.current.address
  for i, w in ipairs(group.members) do
    if w.address == old.address then group:add(new, i) group:remove(old) break end
  end
  -- It would take a tile of its own.
  hl.dispatch(hl.dsp.window.move({ workspace = "special:dopamisk-restart", follow = false, window = from }))
  if shown == old.address then return end
  for i, w in ipairs(group.members) do
    if w.address == shown then hl.dispatch(hl.dsp.group.active({ index = i, window = to })) end
  end
end"#;

/// As the previews of the old one close, Hyprland focuses the window under the
/// cursor, as if the mouse had moved there. For that moment the focus doesn't
/// follow the mouse, nor between a tile and a floating window, which is a
/// setting of its own. A timer of Hyprland's ends it, whatever becomes of us; an
/// earlier restart's may still run, so what's to come back is kept once.
const STILL: &str = r#"pcall(function()
  local follows = dopamisk_follows or {
    follow_mouse = hl.get_config("input.follow_mouse"),
    float_switch_override_focus = hl.get_config("input.float_switch_override_focus"),
  }
  hl.timer(function()
    if dopamisk_follows then hl.config({ input = dopamisk_follows }) end
    dopamisk_follows = nil
  end, { timeout = 1000, type = "oneshot" })
  dopamisk_follows = follows
  hl.config({ input = { follow_mouse = 0, float_switch_override_focus = 0 } })
end)"#;

/// In the new Dopamisk: wait until the `old` one is gone. If the command was
/// killed, its work is done here. Then every window is in view. Not for the UI
/// thread.
pub fn see_off(old: i32) {
    let end = Instant::now() + AT_LAST;
    while is_there(old) {
        if Instant::now() > end {
            // Once: a second swap would undo the first.
            static ONCE: Once = Once::new();
            ONCE.call_once(|| {
                eprintln!("The old Dopamisk was still there: taking over from it");
                if let Err(e) = swap_own(old) {
                    eprintln!("The windows may be in other places: {e:#}");
                }
                kill(old);
            });
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    show_own();
}

fn swap_own(old: i32) -> Result<()> {
    let desktop = Desktop::here().context("no way to swap windows")?;
    let new = windows_of(std::process::id() as i32, &desktop.windows()?);
    desktop.swap(old, &new)
}

/// In the new Dopamisk: bring its windows that took nobody's place into view.
pub fn show_own() {
    let shown = Desktop::here().map(Desktop::show_own);
    if let Some(Err(e)) = shown {
        eprintln!("Some windows may be out of view: {e:#}");
    }
}

/// The process ID that [`COMMAND`] was given.
pub fn old_one(arg: Option<&String>) -> Result<i32> {
    let old = arg.and_then(|a| a.parse().ok());
    old.with_context(|| format!("{COMMAND} is for \"dopamisk restart\" to use"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn window(address: &str, title: &str, more: Value) -> Value {
        let mut window = json!({
            "address": address, "title": title, "pid": 7,
            "workspace": { "name": "1" }, "at": [10, 20], "size": [300, 200],
            "floating": false, "pinned": false, "fullscreen": 0,
            "fullscreenClient": 0, "grouped": [],
        });
        let more = more.as_object().unwrap().clone();
        window.as_object_mut().unwrap().extend(more);
        window
    }

    fn swaps(was: Value, active: &str) -> String {
        let new = window("0xb", "Dopamisk - Map", json!({ "pid": 8 }));
        let lua = swap_all(&named([was].iter()), &named([new].iter()), Some(active));
        let body = lua.split_once("pcall(function()\n").unwrap().1;
        body.split_once("end)").unwrap().0.to_string()
    }

    #[test]
    fn a_tile_is_swapped_and_nothing_else() {
        let was = window("0xa", "Dopamisk - Map", json!({}));
        // Laid out once more, or it would lie over its gaps.
        let swap = "swap(\"address:0xa\", \"address:0xb\")\nlay(\"address:0xb\")\n";
        assert_eq!(swaps(was, "0xc"), swap);
    }

    #[test]
    fn hyprland_gives_the_mouse_its_way_back_by_itself() {
        let lua = swap_all(&HashMap::new(), &HashMap::new(), None);
        // Also if a swap failed: the old one is killed all the same.
        let (_, end) = lua.split_once(STILL).unwrap();
        assert!(end.contains("if not ok"));
        // Nothing is changed before there's a timer to undo it.
        let (timer, off) = (
            STILL.find("hl.timer"),
            STILL.find("follow_mouse = 0, float_switch_override_focus = 0"),
        );
        assert!(timer.is_some() && timer < off);
    }

    #[test]
    fn a_floating_one_gets_its_size_and_the_focus() {
        let more = json!({ "floating": true, "pinned": true });
        let was = window("0xa", "Dopamisk - Map", more);
        assert_eq!(
            swaps(was, "0xa"),
            "swap(\"address:0xa\", \"address:0xb\")\n\
             place(\"address:0xb\", 10, 20, 300, 200)\n\
             pin(\"address:0xb\")\n\
             focus(\"address:0xb\")\n"
        );
    }

    #[test]
    fn full_screen_ends_for_the_swap() {
        let more = json!({ "fullscreen": 2, "fullscreenClient": 1 });
        let was = window("0xa", "Dopamisk - Map", more);
        assert_eq!(
            swaps(was, "0xc"),
            "full(\"address:0xa\", 0, 0)\n\
             swap(\"address:0xa\", \"address:0xb\")\n\
             full(\"address:0xb\", 2, 1)\n"
        );
    }

    #[test]
    fn sway_swaps_and_keeps_the_focus() {
        let leaf = |id: i64, title: &str, pid: i32, focused: bool| json!({ "id": id, "name": title, "pid": pid, "focused": focused });
        let tree = |on_map: bool| {
            json!({ "nodes": [
                { "nodes": [leaf(1, "Fake Game", 9, !on_map), leaf(2, "Dopamisk - Map", 7, on_map)] },
                { "nodes": [], "floating_nodes": [leaf(3, "Dopamisk - Map", 8, false)] },
            ]})
        };
        let said = |tree: &Value| {
            let mut all = Vec::new();
            leaves(tree, &mut all);
            swap_on_sway(&windows_of(7, &all), &windows_of(8, &all), &all)
        };
        let swap = "[con_id=3] swap container with con_id 2";
        assert_eq!(said(&tree(false)), format!("{swap}; [con_id=1] focus"));
        assert_eq!(said(&tree(true)), format!("{swap}; [con_id=3] focus"));
    }

    #[test]
    fn a_window_that_took_no_place_is_brought_into_view() {
        let leaf = |id: i64, pid: i32, app: &str| json!({ "id": id, "name": "Dopamisk - Map", "pid": pid, "app_id": app });
        let hidden = [
            leaf(1, 8, APP_ID_RESTART),
            leaf(2, 7, APP_ID),
            leaf(3, 9, "game"),
        ];
        let tree = json!({ "nodes": [
            { "name": "__i3", "nodes": [{ "name": "__i3_scratch", "nodes": [], "floating_nodes": hidden }] },
            { "name": "DP-1", "nodes": [leaf(4, 8, APP_ID_RESTART)] },
        ]});
        assert_eq!(
            show_on_sway(&tree, 8),
            ["[con_id=1] move container to workspace current; [con_id=1] floating disable"]
        );
        let lua = show(8);
        assert!(lua.contains("w.pid == 8 and") && lua.contains(HIDDEN));
    }

    #[test]
    fn only_windows_of_dopamisk_open_hidden() {
        let class = r#"match = { class = "^dopamisk$", title = "^Dopamisk( - .*)?$" }"#;
        assert!(hide_new().contains(class));
    }

    #[test]
    fn a_running_one_can_be_busy() {
        assert_eq!(answer("ok 12"), Answer::Saved(12));
        assert_eq!(answer("busy"), Answer::Busy);
        for other in ["", "no", "ok", "ok x"] {
            assert_eq!(answer(other), Answer::No);
        }
    }

    #[test]
    fn ctrl_c_works_again_after_a_failed_swap() {
        drop(Undisturbed::new());
        for ends in ENDS {
            // SAFETY: only asks, by setting what it is already.
            let was = unsafe { signal::signal(ends, SigHandler::SigDfl) };
            assert_eq!(was, Ok(SigHandler::SigDfl));
        }
    }

    #[test]
    fn only_a_dopamisk_is_stopped() {
        assert!(freeze(1).is_err() && freeze(i32::MAX).is_err());
    }

    #[test]
    fn only_dopamisks_windows_are_touched() {
        assert!(is_ours("Dopamisk") && is_ours("Dopamisk - Map"));
        assert!(!is_ours("Dopamisk: a page") && !is_ours("EVE - Ana Prime"));
        assert_eq!(address(&json!({ "address": "0x1f\" })" })), None);
    }

    #[test]
    fn a_process_that_runs_is_not_taken_for_a_frozen_one() {
        assert!(!is_there(std::process::id() as i32));
        assert!(!is_there(i32::MAX));
    }
}
