// Release builds on Windows run under the GUI subsystem so Windows
// doesn't allocate a console (or launch Windows Terminal) when the
// user double-clicks dopamisk.exe. Debug builds stay on the default
// CONSOLE subsystem so `cargo run` / `cargo xwin run` during dev still
// prints stdout. The tradeoff: release-binary runs from PowerShell no
// longer show println! output in the shell. That's OK — the app is
// GUI-first; the daemon subcommand still works, it just runs headless.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod alerts;
mod assets;
mod clock;
mod clones;
mod config;
mod contracts;
mod cycle_state;
mod daemon;
mod dscan_site;
mod eve_api;
mod eve_data;
mod eve_focus;
mod eve_fonts;
mod eve_login;
mod eve_notifications;
mod eve_settings;
mod eve_workspaces;
mod feed;
mod intel;
mod ipc;
mod keys;
#[cfg(unix)]
mod live_tiles;
mod local_scan;
mod lock;
mod log_tail;
mod mail;
mod map;
mod mining;
mod notifications;
mod notify;
mod open_windows;
mod panel;
mod panel_bridge;
mod paths;
mod pilots;
mod places;
mod preview_common;
mod preview_layout;
mod preview_positions;
mod projects;
mod scanner;
mod source;
mod sovereignty;
mod standings;
mod structures;
mod sync_model;
mod tackled;
#[cfg(test)]
mod test_dir;
mod theme;
mod tray;
mod ui_font;
mod window_manager;

mod version_check;
mod waypoint;

mod eve_match;
#[cfg(unix)]
mod eve_monitor;

#[cfg(unix)]
mod fleet;
#[cfg(unix)]
mod hand_over;
#[cfg(unix)]
mod input_actions;
#[cfg(unix)]
mod keyboard_listener;
#[cfg(unix)]
mod mouse_listener;
#[cfg(unix)]
mod pointer_nudge;
#[cfg(unix)]
mod preview_wayland;
#[cfg(unix)]
mod preview_x11;
#[cfg(unix)]
mod text_render;
#[cfg(unix)]
mod wayland_backends;
#[cfg(unix)]
mod window_places;
#[cfg(unix)]
mod x11_manager;

#[cfg(windows)]
mod preview_windows;
#[cfg(windows)]
mod windows_input;
#[cfg(windows)]
mod windows_manager;

mod windows_helpers;

use anyhow::Result;
use config::{Config, LiveSettings};
use cycle_state::CycleState;
use daemon::Daemon;
use std::env;
use std::sync::Arc;
use std::time::Duration;
use window_manager::WindowManager;

#[cfg(unix)]
use daemonize::Daemonize;
#[cfg(unix)]
use wayland_backends::{GnomeManager, HyprlandManager, KWinManager, SwayManager};
#[cfg(unix)]
use window_manager::{
    detect_display_server, detect_wayland_compositor, DisplayServer, WaylandCompositor,
};
#[cfg(unix)]
use x11_manager::X11Manager;

#[cfg(unix)]
fn create_window_manager() -> Result<Arc<dyn WindowManager>> {
    let display_server = detect_display_server();

    match display_server {
        DisplayServer::X11 => {
            println!("Detected X11 display server");
            Ok(Arc::new(X11Manager::new()?))
        }
        DisplayServer::Wayland => {
            let compositor = detect_wayland_compositor();
            println!(
                "Detected Wayland display server with {:?} compositor",
                compositor
            );

            match compositor {
                WaylandCompositor::Kde => {
                    println!("Using KDE/KWin backend");
                    Ok(Arc::new(KWinManager::new()?))
                }
                WaylandCompositor::Sway => {
                    println!("Using Sway backend");
                    Ok(Arc::new(SwayManager::new()?))
                }
                WaylandCompositor::Hyprland => {
                    println!("Using Hyprland backend");
                    Ok(Arc::new(HyprlandManager::new()?))
                }
                WaylandCompositor::Gnome => {
                    // GNOME runs EVE as XWayland clients; we drive them via
                    // EWMH like the KWin backend. Restack is disabled (Mutter
                    // blocks window positioning) — cycling + previews work.
                    println!("Using GNOME/Mutter backend (XWayland EWMH; restack disabled)");
                    Ok(Arc::new(GnomeManager::new()?))
                }
                WaylandCompositor::Other => {
                    anyhow::bail!(
                        "Unknown Wayland compositor. Supported: KDE Plasma, Sway, Hyprland"
                    )
                }
            }
        }
    }
}

#[cfg(windows)]
fn create_window_manager() -> Result<Arc<dyn WindowManager>> {
    println!("Using Windows backend");
    Ok(Arc::new(windows_manager::WindowsManager::new()?))
}

enum CycleOp {
    Forward,
    Backward,
    Switch(usize),
}

/// Open a fresh log file for the daemonized process, keeping the previous
/// run's as `<name>.old`. Falls back to /dev/null so a broken log directory
/// never stops Dopamisk from starting.
#[cfg(unix)]
fn open_log(dir: &std::path::Path, name: &str) -> std::fs::File {
    let path = dir.join(name);
    let open = || -> std::io::Result<std::fs::File> {
        std::fs::create_dir_all(dir)?;
        let _ = std::fs::rename(&path, dir.join(format!("{name}.old")));
        std::fs::File::create(&path)
    };
    open().unwrap_or_else(|e| {
        eprintln!(
            "Can't write {} ({e}); discarding its output",
            path.display()
        );
        std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/null")
            .expect("/dev/null")
    })
}

#[cfg(unix)]
fn start_command(wm: Arc<dyn WindowManager>, config: Config, mode: panel::Mode) -> Result<()> {
    let live = LiveSettings::from_config(&config);

    // Daemonize so the launching terminal returns immediately while the
    // config panel + daemon thread keep running in the background — same
    // UX as `dopamisk.exe` start on Windows where the GUI process detaches
    // from any console. Pipe child stdout/stderr to log files so a
    // panicking panel start-up doesn't disappear into /dev/null.
    let log_dir = paths::log_dir();
    let stdout = open_log(&log_dir, "stdout.log");
    let stderr = open_log(&log_dir, "stderr.log");
    let daemonize = Daemonize::new()
        .working_directory("/tmp")
        .umask(0o027)
        .stdout(stdout)
        .stderr(stderr);
    if let Err(e) = daemonize.start() {
        eprintln!("Failed to daemonize: {}", e);
        std::process::exit(1);
    }

    // Async update check so the panel's footer can show "NEW VERSION
    // AVAILABLE" once the result lands — same pattern as Windows.
    version_check::start(config.check_for_new_versions);

    // Daemon (cycling, hotkey listeners, preview manager) runs in a
    // worker thread; the config panel owns the main thread,
    // which gpui needs for its event loop.
    if !ipc::daemon_running() {
        let wm_daemon = Arc::clone(&wm);
        let config_daemon = config.clone();
        let live_daemon = Arc::clone(&live);
        std::thread::spawn(move || {
            let mut daemon = Daemon::new(wm_daemon, config_daemon, live_daemon);
            if let Err(e) = daemon.run() {
                eprintln!("Daemon error: {}", e);
            }
        });
        // Brief pause so the IPC socket is bound before the panel opens.
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    // Config panel = the visible app, like the Windows side. Blocks
    // until the user closes the window, at which point the process
    // exits and the daemon thread terminates with it.
    if let Err(e) = panel::run(config, live, mode) {
        eprintln!("Config panel error: {}", e);
    }
    Ok(())
}

#[cfg(windows)]
fn start_command(wm: Arc<dyn WindowManager>, config: Config, mode: panel::Mode) -> Result<()> {
    let live = LiveSettings::from_config(&config);

    // Kick off the GitHub-release check on a detached thread. The
    // config panel's footer renders a "NEW VERSION AVAILABLE" link
    // once the result lands (~1s after launch on a normal connection).
    version_check::start(config.check_for_new_versions);

    // If a separate daemon is already running (e.g. the user invoked
    // `dopamisk.exe daemon` in headless mode), don't spawn a duplicate —
    // just open the config panel. Edits propagate via hot-reload.
    if !ipc::daemon_running() {
        let wm_daemon = Arc::clone(&wm);
        let config_daemon = config.clone();
        let live_daemon = Arc::clone(&live);
        std::thread::spawn(move || {
            let mut daemon = Daemon::new(wm_daemon, config_daemon, live_daemon);
            if let Err(e) = daemon.run() {
                eprintln!("Daemon error: {}", e);
            }
        });
        // Brief pause so the IPC socket is bound before the panel opens.
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    // The config panel is the visible app — it shows in the taskbar and
    // owns the process's main thread. It blocks here until the user
    // closes the window; on close, the process exits and the daemon
    // thread terminates with it. The shared LiveSettings lets the panel
    // push slider changes straight to the preview manager without
    // waiting for a save-to-disk round-trip.
    if let Err(e) = panel::run(config, live, mode) {
        eprintln!("Config panel error: {}", e);
    }
    Ok(())
}

/// Ask an already-running Dopamisk to show its panel (e.g. one closed to
/// the tray). True if its panel took the request, in which case this
/// launch has nothing left to do. A headless daemon, an older version, or
/// one that doesn't answer in time means: start a panel here as before.
fn reopen_running_panel() -> bool {
    running_panel_takes("show".into())
}

/// Send `request` to the running Dopamisk; true if its panel took it.
fn running_panel_takes(request: String) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ipc::request(&request));
    });
    matches!(
        rx.recv_timeout(Duration::from_secs(2)),
        Ok(Ok(reply)) if reply == "ok"
    )
}

/// `dopamisk start` / no-argument launch: reuse a running instance's panel
/// if there is one, otherwise start the daemon and panel.
fn launch(config: Config) -> Result<()> {
    #[cfg(unix)]
    hand_over::clear_left();
    if reopen_running_panel() {
        println!("Dopamisk is already running; showing its window");
        return Ok(());
    }
    println!("Starting Dopamisk");
    start_command(create_window_manager()?, config, panel::Mode::WithDaemon)
}

/// Pids of the other processes running under this binary's name (`comm`,
/// the kernel's short process name).
#[cfg(unix)]
fn other_instances() -> Vec<i32> {
    let comm = |pid: &str| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok();
    let (Some(own), Ok(dir)) = (comm("self"), std::fs::read_dir("/proc")) else {
        return Vec::new();
    };
    dir.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter(|&pid| pid != std::process::id() as i32)
        .filter(|pid| comm(&pid.to_string()).as_ref() == Some(&own))
        .collect()
}

#[cfg(unix)]
fn stop_command() {
    // Not `pkill`: it matches this process too, so `stop` would die here
    // and leave the socket and lock files behind.
    for pid in other_instances() {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
    // The kill is only a request: give them a moment to be gone.
    for _ in 0..100 {
        if other_instances().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_file("/tmp/dopamisk.sock");
    let _ = std::fs::remove_file(paths::lock_file_path());
}

#[cfg(windows)]
fn stop_command() {
    // Ask the daemon to quit cleanly; ignore errors (it may not be running).
    let _ = ipc::send_line("quit");
    // Force-kill any stragglers that didn't respond, but not this process.
    let not_self = format!("PID ne {}", std::process::id());
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/IM", "dopamisk.exe", "/FI", &not_self])
        .output();
    let _ = std::fs::remove_file(paths::lock_file_path());
}

/// `dopamisk restart`: stop whatever runs, then start the daemon and panel.
fn restart_command(config: &Config) -> Result<()> {
    // First, so a compositor that can't be reached leaves the app running.
    let wm = create_window_manager()?;
    println!("Restarting Dopamisk");
    #[cfg(unix)]
    match hand_over::ask_to_save() {
        hand_over::Answer::Saved(old) if config.reopen_windows => match hand_over::swap(old) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(e) => eprintln!("The windows can't keep their places: {e:#}"),
        },
        hand_over::Answer::Busy => {
            anyhow::bail!("Dopamisk still writes EVE's settings, so it wasn't stopped. Try again.")
        }
        _ => {}
    }
    #[cfg(not(unix))]
    let _ = config;
    stop_command();
    // Read after the stop, to get the last settings the panel saved.
    start_command(wm, Config::load()?, panel::Mode::Restarted(None))
}

/// Fallback cycle when no daemon answers IPC: a one-shot window manager
/// does the switch in this process.
fn run_cycle_direct(config: &Config, op: CycleOp) -> Result<()> {
    let wm = create_window_manager()?;
    let windows = wm.get_eve_windows()?;
    if windows.is_empty() {
        return Ok(());
    }

    let character_order = preview_positions::cycle_order(config);

    let mut state = CycleState::new();
    state.set_character_order(character_order.clone());
    state.update_windows(windows);

    if let Ok(active) = wm.get_active_window() {
        state.sync_with_active(active);
    }

    match op {
        CycleOp::Forward => state.cycle_forward(&*wm, config.minimize_inactive)?,
        CycleOp::Backward => state.cycle_backward(&*wm, config.minimize_inactive)?,
        CycleOp::Switch(target) => {
            state.switch_to(
                target,
                &*wm,
                config.minimize_inactive,
                character_order.as_deref(),
            )?;
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    // Declare DPI awareness before any window gets created. SYSTEM_AWARE
    // means Windows reports real monitor DPI instead of bitmap-scaling a
    // virtual 96 DPI canvas — chrome, text, and window dims then need to
    // be scaled manually (see `preview_windows::px`). Without this, users
    // on high-DPI displays get blurry GDI text or weirdly-sized windows
    // depending on launch-order interaction with the panel's own
    // awareness declaration. Ignoring the Result is intentional: the
    // call can fail harmlessly if awareness was already set (e.g. by a
    // hosting process) and we have no recovery.
    //
    // The map (gpui) follows each monitor's DPI itself (WM_DPICHANGED),
    // so its process is per-monitor aware instead, or Windows would
    // stretch it, blurry, on a monitor with another scale.
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
        };
        let gpui = match env::args().nth(1).as_deref() {
            Some("map" | "panel") => true,
            _ => false,
        };
        let context = if gpui {
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
        } else {
            DPI_AWARENESS_CONTEXT_SYSTEM_AWARE
        };
        let _ = SetProcessDpiAwarenessContext(context);
    }

    let args: Vec<String> = env::args().collect();
    let command = args.get(1).map(|s| s.as_str()).unwrap_or("");

    // The old one saved its settings, and changes nothing more after this.
    #[cfg(unix)]
    if command == hand_over::COMMAND {
        hand_over::freeze(hand_over::old_one(args.get(2))?)?;
    }

    let config = Config::load()?;

    // The window manager is built only by the commands that use it.
    // Connecting to the compositor can fail (e.g. a stale
    // HYPRLAND_INSTANCE_SIGNATURE), and that must not break `stop`,
    // `init-config` or the cycle commands, which normally just message
    // the daemon. It also keeps those commands' hot path free of
    // compositor round-trips.
    match command {
        "start" => {
            launch(config)?;
        }

        "daemon" => {
            println!("Starting Dopamisk daemon...");
            let live = LiveSettings::from_config(&config);
            let wm = create_window_manager()?;
            // No window reads the theme here. Cycling needn't wait for it.
            if config.preview_theme(None).is_none() {
                let (config, live) = (config.clone(), Arc::clone(&live));
                std::thread::spawn(move || {
                    let theme = config.preview_theme(Some(&panel::read_seeds(&config)));
                    live.lock().unwrap_or_else(|e| e.into_inner()).theme = theme;
                });
            }
            let mut daemon = Daemon::new(wm, config, live);
            daemon.run()?;
        }

        "list" | "windows" => {
            // Diagnostic: print the EVE clients Dopamisk currently
            // detects, one per line as `<id>\t<title>`. Useful when a
            // user reports "my client isn't showing up" — they can
            // compare this list against what they expect to see. Also
            // the entry point fake-EVE integration tests use to verify
            // the enumeration + filter pipeline end-to-end without
            // booting the real game.
            let windows = create_window_manager()?.get_eve_windows()?;
            for w in &windows {
                println!("{}\t{}", w.id, w.title);
            }
        }

        "active" => {
            // Diagnostic: print the currently-focused EVE client as
            // `<id>\t<title>`, or nothing (empty output, exit 0) if
            // the focused window isn't an EVE client. Integration
            // tests rely on this to assert that cycle / switch
            // operations changed focus to the expected client.
            let wm = create_window_manager()?;
            let active = wm.get_active_window().unwrap_or(0);
            if active != 0 {
                let windows = wm.get_eve_windows()?;
                if let Some(w) = windows.iter().find(|w| w.id == active) {
                    println!("{}\t{}", w.id, w.title);
                }
            }
        }

        "stack" => {
            println!("Stacking EVE windows...");
            let wm = create_window_manager()?;
            let windows = wm.get_eve_windows()?;

            println!(
                "Centering {} EVE clients ({}x{}) on {}x{} display",
                windows.len(),
                config.eve_width,
                config.eve_height_adjusted(),
                config.display_width,
                config.display_height
            );

            wm.stack_windows(&windows, &config)?;

            println!("✓ Stacked {} windows", windows.len());
        }

        "cycle-forward" | "forward" | "f" => {
            if daemon::send_command("forward").is_ok() {
                return Ok(());
            }
            lock::with_cycle_lock(|| run_cycle_direct(&config, CycleOp::Forward))?;
        }

        "cycle-backward" | "backward" | "b" => {
            if daemon::send_command("backward").is_ok() {
                return Ok(());
            }
            lock::with_cycle_lock(|| run_cycle_direct(&config, CycleOp::Backward))?;
        }

        "local-scan-snapshot" => match ipc::request("local-scan-snapshot") {
            Ok(reply) if reply == "ok" => {
                println!("Saving every EVE client's next frame for the threat watchers;");
                println!("the daemon log says where (usually ~/.local/state/dopamisk/scan).");
            }
            Ok(_) => println!(
                "Nothing is captured: make an In-Game Threat alert first, or turn them on again."
            ),
            Err(e) => println!("Dopamisk isn't running ({e})"),
        },

        "map" => {
            // `dopamisk map The Forge` works unquoted too.
            let name = args.get(2..).map(|words| words.join(" "));
            let at = match name.filter(|n| !n.is_empty()) {
                Some(name) => match map::find(&name) {
                    Some(id) => Some(id),
                    None => anyhow::bail!("no region or system named {name:?}"),
                },
                None => None,
            };
            let request = at.map_or("map".into(), |id| format!("map:{id}"));
            if !running_panel_takes(request) {
                // Nobody to ask: the map alone, until it's closed.
                let live = LiveSettings::from_config(&config);
                let at = panel_bridge::UiRequest::ShowOnMap(at);
                panel::run(config, live, panel::Mode::Window(at))?;
            }
        }

        // Development: the panel's window alone, with no daemon and no
        // tray, e.g. to try it in a sandbox.
        "panel" => {
            let live = LiveSettings::from_config(&config);
            panel::run(config, live, panel::Mode::Alone)?;
        }

        "stop" => {
            println!("Stopping Dopamisk...");
            stop_command();
            println!("✓ Dopamisk stopped");
        }

        "restart" => {
            restart_command(&config)?;
        }

        // From `dopamisk restart`, for itself.
        #[cfg(unix)]
        hand_over::COMMAND => {
            let old = hand_over::old_one(args.get(2))?;
            let mode = panel::Mode::Restarted(Some(old));
            start_command(create_window_manager()?, config, mode)?;
        }

        "init-config" => {
            Config::save_default()?;
        }

        // No command arg → go straight to the GUI start path. On Windows
        // this matches a double-click from Explorer; on Linux it matches
        // launching from a `.desktop` entry where no args are passed.
        "" => {
            launch(config)?;
        }

        // Handle switch command or numeric shorthand
        cmd => {
            // Check for "switch N" format
            let target = if cmd == "switch" {
                args.get(2).and_then(|s| s.parse::<usize>().ok())
            } else {
                // Check if it's just a number (shorthand)
                cmd.parse::<usize>().ok()
            };

            if let Some(target) = target {
                if daemon::send_command(&format!("switch:{}", target)).is_ok() {
                    return Ok(());
                }
                lock::with_cycle_lock(|| run_cycle_direct(&config, CycleOp::Switch(target)))?;
            } else {
                println!();
                println!("D O P A M I S K");
                println!();
                println!("Questions or suggestions?");
                println!("Open an issue at https://github.com/jtheoof/dopamisk/issues");
                println!();
                println!("Usage:");
                println!("  dopamisk start         - Start everything (daemon + previews + config panel)");
                println!("  dopamisk stop          - Stop all Dopamisk processes");
                println!("  dopamisk restart       - Stop, then start everything again");
                println!("  dopamisk stack         - Restack EVE windows");
                println!("  dopamisk forward       - Cycle forward");
                println!("  dopamisk backward      - Cycle backward");
                println!("  dopamisk switch N      - Switch to client N (targeted cycling)");
                println!("  dopamisk N             - Shorthand for switch N");
                println!("  dopamisk init-config   - Create default config.toml");
                println!("  dopamisk map [NAME]    - Open the map, at a region or system");
                println!();
                println!("Advanced:");
                println!("  dopamisk daemon        - Start daemon only (headless)");
                println!("  dopamisk panel         - Open the config panel alone, with no daemon or tray (development)");
                println!("  dopamisk list          - Print detected EVE clients (diagnostic)");
                println!("  dopamisk local-scan-snapshot - Save each client's frame for the threat watchers");
                println!(
                    "  dopamisk active        - Print currently-focused EVE client (diagnostic)"
                );
                println!();
                println!("Quick start:");
                println!("  dopamisk start         # Starts in background automatically");
            }
        }
    }

    Ok(())
}
