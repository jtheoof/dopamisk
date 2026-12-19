//! System tray icon, shown while "close to tray" is on.
//!
//! Linux uses a StatusNotifierItem over D-Bus (`sni`), the protocol KDE
//! Plasma, waybar's tray module and GNOME's AppIndicator extension
//! display. Windows uses the notification area (`win`).
//!
//! The menu offers Open, Open Map (builds with the `map` feature), Hide
//! or Show Previews, Restack (where supported), Stop EVE Clients (Linux) and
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
        Action::StopClients => {
            if crate::daemon::send_command("stop-clients").is_ok() {
                panel_bridge::request(UiRequest::ClientsStopping);
            }
        }
        Action::Quit => {
            panel_bridge::request(UiRequest::Quit);
        }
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

/// Show the tray icon. Fails when the desktop has nowhere to show it (on
/// Linux: no StatusNotifierItem host is running), with a reason for the
/// panel to display.
pub fn spawn(live: Arc<Mutex<LiveSettings>>, restack_supported: bool) -> Result<Tray, String> {
    platform::spawn(live, restack_supported).map(|handle| Tray { _handle: handle })
}
