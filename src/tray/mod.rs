//! System tray icon, shown while "close to tray" is on.
//!
//! Linux uses a StatusNotifierItem over D-Bus (`sni`), the protocol KDE
//! Plasma, waybar's tray module and GNOME's AppIndicator extension
//! display. Windows uses the notification area (`win`).
//!
//! The menu offers Open, Open map (builds with the `map` feature), Toggle
//! previews, Restack (where supported), Stop EVE clients (Linux) and
//! Quit; a left click opens the panel. Actions that change panel state go
//! to the panel through `panel_bridge` so they persist like panel edits.

use crate::config::LiveSettings;
use crate::panel_bridge::{self, UiRequest};
use std::sync::{Arc, Mutex};

#[cfg(unix)]
mod sni;
#[cfg(windows)]
mod win;

#[cfg(unix)]
use sni as platform;
#[cfg(windows)]
use win as platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    /// The region map, in its own process (`dopamisk map`). Only listed
    /// in builds with the `map` feature.
    OpenMap,
    TogglePreviews,
    Restack,
    /// Close every EVE client (the daemon's `stop-clients`).
    #[cfg(unix)]
    StopClients,
    Quit,
}

fn dispatch(action: Action) {
    match action {
        Action::Open => {
            panel_bridge::request(UiRequest::Open);
        }
        Action::OpenMap => open_map(),
        Action::TogglePreviews => {
            panel_bridge::request(UiRequest::TogglePreviews);
        }
        Action::Restack => {
            let _ = crate::daemon::send_command("stack");
        }
        #[cfg(unix)]
        Action::StopClients => {
            if crate::daemon::send_command("stop-clients").is_ok() {
                panel_bridge::request(UiRequest::ClientsStopping);
            }
        }
        Action::Quit => {
            close_map();
            panel_bridge::request(UiRequest::Quit);
        }
    }
}

/// The map process started from the tray, while it runs.
#[cfg(feature = "map")]
static MAP: Mutex<Option<std::process::Child>> = Mutex::new(None);

/// Start the map in its own process, as gpui wants the main thread the
/// panel already has. While the one started before is still open, do
/// nothing (it isn't raised: a known gap of the proof of concept).
fn open_map() {
    #[cfg(feature = "map")]
    {
        let mut map = MAP.lock().unwrap();
        if let Some(child) = map.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return;
            }
        }
        match map_exe().and_then(|exe| std::process::Command::new(exe).arg("map").spawn()) {
            Ok(child) => {
                *map = Some(child);
                reap_map();
            }
            Err(e) => eprintln!("couldn't start the map: {e}"),
        }
    }
}

/// This binary, to run as `dopamisk map`. After an upgrade replaced it
/// on disk, Linux reports its path with " (deleted)", which can't be run:
/// `/proc/self/exe` still can (the process is then named `exe`).
#[cfg(feature = "map")]
fn map_exe() -> std::io::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    if !exe.exists() {
        return Ok("/proc/self/exe".into());
    }
    Ok(exe)
}

/// Collect the map process once it exits, so it doesn't linger as a
/// zombie and the next click starts a new one.
#[cfg(feature = "map")]
fn reap_map() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let mut map = MAP.lock().unwrap();
            if let Some(child) = map.as_mut() {
                if !matches!(child.try_wait(), Ok(None)) {
                    *map = None;
                }
            }
        });
    });
}

/// Close the map started from the tray, if it's open: Quit takes it
/// along.
fn close_map() {
    #[cfg(feature = "map")]
    if let Some(mut child) = MAP.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A live tray icon; dropping it removes the icon.
pub struct Tray {
    _handle: platform::Handle,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tray")
    }
}

/// Push the current preview visibility to the tray menu's "Hide previews" /
/// "Show previews" entry. Call after anything flips `LiveSettings.show_previews`; the
/// menu otherwise only re-reads it when the user clicks an item, which is
/// before the panel has applied a tray toggle. No-op without a tray.
pub fn refresh() {
    platform::refresh();
}

/// Show the tray icon. Fails when the desktop has nowhere to show it (on
/// Linux: no StatusNotifierItem host is running), with a reason for the
/// panel to display.
pub fn spawn(live: Arc<Mutex<LiveSettings>>, restack_supported: bool) -> Result<Tray, String> {
    platform::spawn(live, restack_supported).map(|handle| Tray { _handle: handle })
}
