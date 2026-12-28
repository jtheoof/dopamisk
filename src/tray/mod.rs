//! System tray icon, shown while "close to tray" is on.
//!
//! Linux uses a StatusNotifierItem over D-Bus (`sni`), the protocol KDE
//! Plasma, waybar's tray module and GNOME's AppIndicator extension
//! display. Windows uses the notification area (`win`).
//!
//! The menu offers Open Main Window (Linux: while there's no dock), Open
//! Settings (Linux), Open Map (builds with the `map` feature), Hide
//! or Show Previews, Restack (where supported), Stop EVE Clients (Linux) and
//! Quit; a left click opens the first of them. Actions that change panel state go
//! to the panel through `panel_bridge` so they persist like panel edits.

use crate::config::LiveSettings;
use crate::panel_bridge::{self, UiRequest};
use std::sync::atomic::{AtomicBool, Ordering};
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
    #[cfg(unix)]
    OpenSettings,
    /// The map's window. Only listed in builds with the `map` feature.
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
        #[cfg(unix)]
        Action::OpenSettings => {
            panel_bridge::request(UiRequest::OpenSettings);
        }
        Action::OpenMap => {
            panel_bridge::request(UiRequest::ShowOnMap(None));
        }
        Action::TogglePreviews => {
            panel_bridge::request(UiRequest::TogglePreviews);
        }
        Action::Restack => {
            let _ = crate::daemon::send_command("stack");
        }
        #[cfg(unix)]
        Action::StopClients => stop_clients(),
        Action::Quit => {
            panel_bridge::request(UiRequest::Quit);
        }
    }
}

/// Whether an EVE client runs, for "Stop EVE Clients" to be there to press.
#[cfg(unix)]
pub fn clients_running() -> bool {
    !crate::eve_match::running_client_pids().is_empty()
}

/// Close every EVE client, and tell the Sync tab, which may copy settings
/// once they're gone. The tray's "Stop EVE Clients" and the dock's.
#[cfg(unix)]
pub fn stop_clients() {
    match crate::daemon::send_command("stop-clients") {
        Ok(()) => {
            panel_bridge::request(UiRequest::ClientsStopping);
        }
        Err(e) => eprintln!("Couldn't ask the daemon to stop the clients: {e:#}"),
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

/// Push the current preview visibility to the tray menu's "Hide Previews" /
/// "Show Previews" entry. Call after anything flips `LiveSettings.show_previews`; the
/// menu otherwise only re-reads it when the user clicks an item, which is
/// before the panel has applied a tray toggle. No-op without a tray.
pub fn refresh() {
    platform::refresh();
}

/// Whether there's a dock, which does what the Main Window is for.
static DOCKED: AtomicBool = AtomicBool::new(false);

/// Tell the menu whether there's a dock: a click then opens Settings, and
/// so "Open Main Window" isn't in it.
pub fn set_docked(docked: bool) {
    if DOCKED.swap(docked, Ordering::Relaxed) != docked {
        refresh();
    }
}

/// Whether the desktop's tray is there. It goes when the bar that has it is
/// restarted, and Dopamisk's icon with it.
static SHOWN: AtomicBool = AtomicBool::new(true);

/// Whether the icon can be seen, while there's a [`Tray`].
pub fn is_shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

/// The desktop's tray went, or it's back.
#[cfg(unix)]
fn set_shown(shown: bool) {
    if SHOWN.swap(shown, Ordering::Relaxed) != shown {
        panel_bridge::request(UiRequest::TrayChanged);
    }
}

/// Show the tray icon. Fails when the desktop has nowhere to show it (on
/// Linux: no StatusNotifierItem host is running), with a reason for the
/// panel to display.
pub fn spawn(live: Arc<Mutex<LiveSettings>>, restack_supported: bool) -> Result<Tray, String> {
    platform::spawn(live, restack_supported).map(|handle| Tray { _handle: handle })
}
