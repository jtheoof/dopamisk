//! Whether the workspace shown on a monitor has an EVE client, for the dock to
//! be only there: see `panel::dock`.
//!
//! - **Hyprland** and **Sway** say when another workspace is shown and when a
//!   window opens, closes or moves: see [`watch`]. Nothing is asked in between.
//! - **KDE Plasma** and others with a dock don't tell other programs both what's
//!   shown on each monitor and where the clients are: see [`supported`].
//! - **GNOME and X11** have no dock.
//!
//! Which workspaces count is worked out in [`places`], from what the desktop
//! says.

use std::collections::BTreeSet;

#[cfg(unix)]
mod places;
#[cfg(unix)]
mod watch;

#[cfg(unix)]
pub use watch::spawn;

/// What's known of the clients and the workspaces shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Eve {
    /// The desktop doesn't answer, or there's no telling where the clients are.
    Unknown,
    /// By connector name, the monitors that show a workspace with a client, and
    /// those with a client on any of their workspaces. None while none runs.
    On {
        shown: BTreeSet<String>,
        any: BTreeSet<String>,
    },
}

impl Eve {
    /// Whether a dock that's only where EVE is shows on the monitor `screen`.
    /// While that monitor has no client at all, it's only there without a tray
    /// icon, or there would be no way back to Dopamisk's windows.
    pub fn shows_dock(&self, screen: &str, tray: bool) -> bool {
        match self {
            Eve::Unknown => true,
            Eve::On { shown, any } => shown.contains(screen) || (!any.contains(screen) && !tray),
        }
    }
}

/// Whether this desktop says which workspace is shown and where the clients are.
#[cfg(unix)]
pub fn supported() -> bool {
    use crate::window_manager::{
        detect_display_server, detect_wayland_compositor, DisplayServer, WaylandCompositor,
    };
    detect_display_server() == DisplayServer::Wayland
        && matches!(
            detect_wayland_compositor(),
            WaylandCompositor::Hyprland | WaylandCompositor::Sway
        )
}

#[cfg(not(unix))]
pub fn supported() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(shown: &[&str], any: &[&str]) -> Eve {
        let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        Eve::On {
            shown: set(shown),
            any: set(any),
        }
    }

    #[test]
    fn the_dock_is_where_eve_is() {
        // On another workspace of the second one.
        let eve = on(&["DP-1"], &["DP-1", "DP-2"]);
        assert!(eve.shows_dock("DP-1", true) && eve.shows_dock("DP-1", false));
        assert!(!eve.shows_dock("DP-2", true) && !eve.shows_dock("DP-2", false));
    }

    #[test]
    fn a_monitor_without_a_client_is_as_if_none_ran() {
        let eve = on(&["DP-1"], &["DP-1"]);
        assert!(eve.shows_dock("DP-2", false));
        assert!(!eve.shows_dock("DP-2", true));
    }

    #[test]
    fn there_is_always_a_way_back() {
        assert!(on(&[], &[]).shows_dock("DP-1", false));
        assert!(!on(&[], &[]).shows_dock("DP-1", true));
        assert!(Eve::Unknown.shows_dock("DP-1", true));
    }
}
